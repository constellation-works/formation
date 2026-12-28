//! Request input rules and read filters.

use cw_base::{Error, Kind};
use formation_store::RosterSeat;
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ADMIRAL, GENERAL, Request, RequestOption, RequestSettlement, RequestState, identifier,
};
use std::collections::BTreeSet;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::Filter;
use crate::app::grant::ALL_WORKSPACES;
use crate::app::roster::catalog::GroupVersion;
use crate::app::roster::chain;

const MAX_TEXT_BYTES: usize = 4096;

const MIN_OPTIONS: usize = 2;

const MAX_OPTIONS: usize = 4;

const MAX_LABEL_BYTES: usize = 16;

/// Roles whose requests the chief holds first.
const CHIEF_ROUTED: [&str; 3] = ["captain", "advisor", "aide"];

const CHIEF: &str = "chief";

const CAPTAIN: &str = "captain";

const COLONEL: &str = "colonel";

const LIEUTENANT: &str = "lieutenant";

const SERGEANT: &str = "sergeant";

const MAJOR: &str = "major";

const PRIVATE: &str = "private";

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("pass --as <seat> or join this group from your session before changing a request")]
    SeatRequired,
    #[error("unauthorized session: {0}")]
    UnauthorizedSession(String),
    #[error("private subagents hold no Formation seat, mailbox, grant or independent assignment")]
    PrivateNoSeat,
    #[error("seat `{0}` has not joined this group; run `formation mail join` first")]
    UnjoinedSeat(String),
    #[error(
        "{0:?} is not a seat of this group and is on none of its requests; \
         `formation roster list` shows the seats"
    )]
    UnknownName(String),
    #[error("no request {0:?} in this group; use `formation request list` to see ids")]
    UnknownRequest(String),
    #[error("request `{0}` is already settled")]
    Settled(String),
    #[error("seat `{0}` does not hold request `{1}` (holder: {2})")]
    NotHolder(String, String, String),
    #[error("seat `{0}` is a former parent no longer in `{1}`'s reporting chain")]
    FormerParent(String, String),
    #[error("`--{0}` must contain one line of text of at most {MAX_TEXT_BYTES} bytes")]
    InvalidText(&'static str),
    #[error("provide two to four `--option 'label: text'` flags with distinct ASCII labels")]
    InvalidOptions,
    #[error("option {0:?} is unknown; choose one of {1}")]
    UnknownOption(String, String),
    #[error("workspace {0:?} is not in the applied roster; choose `all`{1}")]
    UnknownWorkspace(String, String),
    #[error(
        "group-wide binding `all` cannot be settled by a seat; ask the {0} or open a request naming each bound workspace"
    )]
    RoomWideBinding(&'static str),
    #[error(
        "record {record:?} already has a ruling: {ruling}; open with `--after {id}` to follow it up"
    )]
    RulingExists {
        record: String,
        id: String,
        ruling: String,
    },
    #[error("`--after` names a request to follow up, and this record has no standing ruling")]
    NoRulingToFollow,
    #[error("`--note` on a pass requires `--recommend <option>`")]
    NoteRequiresRecommendation,
    #[error("invalid `--since` {0:?}; use an RFC 3339 timestamp with an offset")]
    InvalidSince(String),
    #[error("a joined seat must pass --general to reopen a request")]
    AdmiralRequired,
    #[error("`--source` is for a joined seat recording the {0}'s chat answer")]
    AdmiralSourceFromTerminal(&'static str),
    #[error("request `{0}` is not settled")]
    NotSettled(String),
    #[error("the current roster has no chief")]
    NoChief,
    #[error("the current roster has more than one chief ({0}); name one as `reports_to` for `{1}`")]
    AmbiguousChief(String, String),
    #[error("`{0}` reports to `{1}`, which is not a chief seat; a request must go to the chief")]
    ParentNotChief(String, String),
    #[error("the current group roster has no colonel")]
    NoColonel,
    #[error(
        "the current group roster has more than one colonel ({0}); name one as `reports_to` for `{1}`"
    )]
    AmbiguousColonel(String, String),
    #[error(
        "`{0}` reports to `{1}`, which is not a colonel seat; a request must go to the colonel"
    )]
    ParentNotColonel(String, String),
    #[error("`{0}` reports to `{1}`, which is not a valid parent ({2})")]
    InvalidParent(String, String, &'static str),
    #[error("seat `{0}` has unsupported rank `{1}` for this group version")]
    UnsupportedRank(String, String),
    #[error(
        "`{0}` is a {1} with no `reports_to`, so its request has no holder; \
         set `reports_to` for `{0}` in the roster and retry"
    )]
    ParentRequired(String, String),
    #[error(
        "cross-group carry requires explicit named source (`--from <group>`) and destination (`--group <group>`) endpoints"
    )]
    CarryEndpointsRequired,
    #[error("source and destination groups must be distinct for cross-group carry (`{0}`)")]
    CarrySameEndpoint(String),
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        let code = match &failure {
            Failure::AdmiralRequired => "admiral_required",
            Failure::AdmiralSourceFromTerminal(_) => "source_from_terminal",
            Failure::NotSettled(_) => "request_not_settled",
            Failure::NoChief => "chief_required",
            Failure::AmbiguousChief(..) => "chief_ambiguous",
            Failure::ParentNotChief(..) => "request_parent_not_chief",
            Failure::NoColonel => "colonel_required",
            Failure::AmbiguousColonel(..) => "colonel_ambiguous",
            Failure::ParentNotColonel(..) => "request_parent_not_colonel",
            Failure::InvalidParent(..) => "request_parent_invalid",
            Failure::UnsupportedRank(..) => "unknown_rank",
            Failure::ParentRequired(..) => "request_parent_required",
            Failure::SeatRequired => "seat_required",
            Failure::UnauthorizedSession(_) => "unauthorized_session",
            Failure::PrivateNoSeat => "private_no_seat",
            Failure::UnjoinedSeat(_) | Failure::UnknownName(_) => "unknown_seat",
            Failure::UnknownRequest(_) => "unknown_request",
            Failure::Settled(_) => "request_settled",
            Failure::NotHolder(..) => "request_not_holder",
            Failure::FormerParent(..) => "not_authorized",
            Failure::InvalidText(_) => "invalid_request_text",
            Failure::InvalidOptions => "invalid_options",
            Failure::UnknownOption(..) => "unknown_option",
            Failure::UnknownWorkspace(..) => "unknown_workspace",
            Failure::RoomWideBinding(_) => "room_wide_binding",
            Failure::RulingExists { .. } => "ruling_exists",
            Failure::NoRulingToFollow => "invalid_after",
            Failure::NoteRequiresRecommendation => "note_requires_recommendation",
            Failure::InvalidSince(_) => "invalid_since",
            Failure::CarryEndpointsRequired => "carry_endpoints_required",
            Failure::CarrySameEndpoint(_) => "invalid_transfer",
        };
        Self::new(Kind::Refused, code, failure)
    }
}

pub(super) struct ListFilter {
    waiting: Option<String>,
    settled_by: Option<String>,
    relayed: bool,
    since: Option<OffsetDateTime>,
}

impl ListFilter {
    pub(super) fn parse(filter: Filter) -> Result<Self, Error> {
        let since = filter
            .since
            .map(|value| {
                OffsetDateTime::parse(&value, &Rfc3339).map_err(|_| Failure::InvalidSince(value))
            })
            .transpose()?;
        Ok(Self {
            waiting: filter.waiting,
            settled_by: filter.settled_by,
            relayed: filter.relayed,
            since,
        })
    }

    /// Refuse a filter that names nobody in the group: an empty list would read as "nothing waits".
    /// `seats` holds every seat, retired ones included.
    pub(super) fn require_known(
        &self,
        version: GroupVersion,
        seats: &BTreeSet<String>,
        requests: &[Request],
    ) -> Result<(), Error> {
        for name in [&self.waiting, &self.settled_by].into_iter().flatten() {
            let known = name == version.operator()
                || seats.contains(name)
                || requests.iter().any(|request| names(request, name));
            if !known {
                return Err(Failure::UnknownName(name.clone()).into());
            }
        }
        Ok(())
    }

    pub(super) fn matches_for(&self, version: GroupVersion, request: &Request) -> bool {
        let operator = version.operator();
        let by_ruling = self.settled_by.is_some() || self.relayed;
        let settled_match = |entry: &RequestSettlement| {
            self.settled_by
                .as_ref()
                .is_none_or(|seat| seat == &entry.seat)
                && (!self.relayed || relay(&request.asker, entry).is_some())
                && self.since.is_none_or(|since| entry.at >= since)
        };
        let reopened_match = |entry: &RequestSettlement| {
            self.relayed
                && self.settled_by.is_none()
                && reopen_relay(&request.asker, entry).is_some()
                && self
                    .since
                    .is_none_or(|since| entry.reopened_at.is_some_and(|at| at >= since))
        };
        let ruled = |entry: &RequestSettlement| settled_match(entry) || reopened_match(entry);
        let overturned = request.overturned.iter().any(ruled);
        match &request.state {
            RequestState::Open { holder } => {
                if (by_ruling && !overturned)
                    || self.waiting.as_ref().is_some_and(|name| {
                        if name == operator {
                            holder.as_deref().is_some_and(|seat| seat != operator)
                        } else {
                            holder.as_deref() != Some(name.as_str())
                        }
                    })
                {
                    return false;
                }
            }
            RequestState::Settled(settlement) => {
                if self.waiting.is_some() {
                    return false;
                }
                if by_ruling {
                    return ruled(settlement) || overturned;
                }
            }
        }

        self.since.is_none_or(|since| {
            request.updated_at >= since || request.advice.iter().any(|advice| advice.at >= since)
        })
    }
}

/// How an answer of the operator that a seat recorded reached the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relay<'a> {
    /// The seat that recorded the answer.
    pub by: &'a str,
    /// Whether that seat had asked the question itself.
    pub self_entered: bool,
}

/// The relay behind `settlement`, or none when a seat decided under its own authority or the
/// operator settled from a terminal.
pub fn relay<'a>(asker: &str, settlement: &'a RequestSettlement) -> Option<Relay<'a>> {
    let by = settlement.entered_by.as_deref()?;
    (matches!(settlement.seat.as_str(), ADMIRAL | GENERAL) && !settlement.terminal).then(|| Relay {
        by,
        self_entered: by == asker,
    })
}

/// The relay behind reopening `settlement`, or none when the operator reopened from a terminal
/// or the record predates reopen tracking.
pub fn reopen_relay<'a>(asker: &str, settlement: &'a RequestSettlement) -> Option<Relay<'a>> {
    let by = settlement.reopened_by.as_deref()?;
    (!settlement.reopened_terminal).then(|| Relay {
        by,
        self_entered: by == asker,
    })
}

/// Who reopened an overturned settlement, in words, or none when the record predates reopen
/// tracking.
pub fn reopener(asker: &str, settlement: &RequestSettlement, operator: &str) -> Option<String> {
    if let Some(relay) = reopen_relay(asker, settlement) {
        let own = if relay.self_entered {
            " (self-entered)"
        } else {
            ""
        };
        Some(format!("{operator}, relayed by {}{own}", relay.by))
    } else if settlement.reopened_terminal {
        Some(format!("{operator} (from a terminal)"))
    } else {
        None
    }
}

/// Who decided, in words: a seat, the operator from a terminal, or the operator as a seat relayed
/// him.
pub fn decider(asker: &str, settlement: &RequestSettlement) -> String {
    let seat = &settlement.seat;
    match relay(asker, settlement) {
        Some(relay) => {
            let own = if relay.self_entered {
                " (self-entered)"
            } else {
                ""
            };
            format!("{seat}, relayed by {}{own}", relay.by)
        }
        // An early record of the operator's answer that does not say who entered it.
        None if matches!(seat.as_str(), ADMIRAL | GENERAL) && !settlement.terminal => {
            format!("{seat} (who entered it is not recorded)")
        }
        None => seat.clone(),
    }
}

/// Whether `name` asked, holds, advised on or settled `request`.
fn names(request: &Request, name: &str) -> bool {
    let now = match &request.state {
        RequestState::Open { holder } => holder.as_deref() == Some(name),
        RequestState::Settled(settlement) => settlement.seat == name,
    };
    now || request.asker == name
        || request.advice.iter().any(|advice| advice.seat == name)
        || request.overturned.iter().any(|entry| entry.seat == name)
}

/// Pick who holds a request the asker opens under `version`.
pub(super) fn holder_for(
    version: GroupVersion,
    asker: &RosterSeat,
    roster: &[RosterSeat],
) -> Result<Option<String>, Error> {
    match version {
        GroupVersion::Legacy => holder_legacy(asker, roster),
        GroupVersion::Platoon => holder_platoon(asker, roster),
    }
}

fn holder_legacy(asker: &RosterSeat, roster: &[RosterSeat]) -> Result<Option<String>, Error> {
    if !CHIEF_ROUTED.contains(&asker.role.as_str()) {
        return match (&asker.reports_to, asker.role.as_str()) {
            (None, role) if role != CHIEF => {
                Err(Failure::ParentRequired(asker.name.clone(), asker.role.clone()).into())
            }
            (parent, _) => Ok(parent.clone()),
        };
    }
    let is_chief = |name: &str| {
        roster
            .iter()
            .any(|seat| seat.name == name && seat.role == CHIEF)
    };
    if let Some(parent) = &asker.reports_to {
        if is_chief(parent) {
            return Ok(Some(parent.clone()));
        }
        return Err(Failure::ParentNotChief(asker.name.clone(), parent.clone()).into());
    }
    let mut chiefs = roster.iter().filter(|seat| seat.role == CHIEF);
    match (chiefs.next(), chiefs.next()) {
        (None, _) => Err(Failure::NoChief.into()),
        (Some(chief), None) => Ok(Some(chief.name.clone())),
        (Some(first), Some(second)) => Err(Failure::AmbiguousChief(
            format!("{}, {}", first.name, second.name),
            asker.name.clone(),
        )
        .into()),
    }
}

/// Platoon-command open routing:
/// `sergeant -> lieutenant -> optional captain -> colonel -> general` and `major -> colonel`.
fn holder_platoon(asker: &RosterSeat, roster: &[RosterSeat]) -> Result<Option<String>, Error> {
    let find_parent = |name: &str| roster.iter().find(|seat| seat.name == name);
    match asker.role.as_str() {
        PRIVATE => Err(Failure::PrivateNoSeat.into()),
        COLONEL => match asker.reports_to.as_deref() {
            None | Some(GENERAL) => Ok(Some(GENERAL.to_owned())),
            Some(other) => Err(Failure::InvalidParent(
                asker.name.clone(),
                other.to_owned(),
                "colonel may report only to `general`",
            )
            .into()),
        },
        MAJOR | CAPTAIN => {
            if let Some(parent) = asker.reports_to.as_deref() {
                if find_parent(parent).is_some_and(|seat| seat.role == COLONEL) {
                    return Ok(Some(parent.to_owned()));
                }
                return Err(
                    Failure::ParentNotColonel(asker.name.clone(), parent.to_owned()).into(),
                );
            }
            let mut colonels = roster.iter().filter(|seat| seat.role == COLONEL);
            match (colonels.next(), colonels.next()) {
                (None, _) => Err(Failure::NoColonel.into()),
                (Some(colonel), None) => Ok(Some(colonel.name.clone())),
                (Some(first), Some(second)) => Err(Failure::AmbiguousColonel(
                    format!("{}, {}", first.name, second.name),
                    asker.name.clone(),
                )
                .into()),
            }
        }
        LIEUTENANT => {
            let Some(parent) = asker.reports_to.as_deref() else {
                return Err(Failure::ParentRequired(asker.name.clone(), asker.role.clone()).into());
            };
            if find_parent(parent)
                .is_some_and(|seat| matches!(seat.role.as_str(), CAPTAIN | COLONEL))
            {
                Ok(Some(parent.to_owned()))
            } else {
                Err(Failure::InvalidParent(
                    asker.name.clone(),
                    parent.to_owned(),
                    "lieutenant must report to a captain or colonel",
                )
                .into())
            }
        }
        SERGEANT => {
            let Some(parent) = asker.reports_to.as_deref() else {
                return Err(Failure::ParentRequired(asker.name.clone(), asker.role.clone()).into());
            };
            if find_parent(parent).is_some_and(|seat| seat.role == LIEUTENANT) {
                Ok(Some(parent.to_owned()))
            } else {
                Err(Failure::InvalidParent(
                    asker.name.clone(),
                    parent.to_owned(),
                    "sergeant must report to a lieutenant",
                )
                .into())
            }
        }
        _ => Err(Failure::UnsupportedRank(asker.name.clone(), asker.role.clone()).into()),
    }
}

/// Choose the next holder when `actor` passes `request` under `version`.
pub(super) fn pass_holder_for(
    version: GroupVersion,
    actor: &RosterSeat,
    request: &Request,
    roster: &[RosterSeat],
) -> Result<Option<String>, Error> {
    match version {
        GroupVersion::Legacy => match (actor.reports_to.clone(), actor.role.as_str()) {
            (None, CHIEF) => Ok(Some(ADMIRAL.to_owned())),
            (None, _) => {
                Err(Failure::ParentRequired(actor.name.clone(), actor.role.clone()).into())
            }
            (Some(parent), _) => Ok(Some(parent)),
        },
        GroupVersion::Platoon => {
            if actor.role == PRIVATE {
                return Err(Failure::PrivateNoSeat.into());
            }
            check_not_former_parent(version, actor, request, roster)?;
            let find_parent = |name: &str| roster.iter().find(|seat| seat.name == name);
            match actor.role.as_str() {
                COLONEL => match actor.reports_to.as_deref() {
                    None | Some(GENERAL) => Ok(Some(GENERAL.to_owned())),
                    Some(other) => Err(Failure::InvalidParent(
                        actor.name.clone(),
                        other.to_owned(),
                        "colonel may report only to `general`",
                    )
                    .into()),
                },
                MAJOR | CAPTAIN => {
                    let Some(parent) = actor.reports_to.as_deref() else {
                        return Err(Failure::ParentRequired(
                            actor.name.clone(),
                            actor.role.clone(),
                        )
                        .into());
                    };
                    if find_parent(parent).is_some_and(|seat| seat.role == COLONEL) {
                        Ok(Some(parent.to_owned()))
                    } else {
                        Err(Failure::ParentNotColonel(actor.name.clone(), parent.to_owned()).into())
                    }
                }
                LIEUTENANT => {
                    let Some(parent) = actor.reports_to.as_deref() else {
                        return Err(Failure::ParentRequired(
                            actor.name.clone(),
                            actor.role.clone(),
                        )
                        .into());
                    };
                    if find_parent(parent)
                        .is_some_and(|seat| matches!(seat.role.as_str(), CAPTAIN | COLONEL))
                    {
                        Ok(Some(parent.to_owned()))
                    } else {
                        Err(Failure::InvalidParent(
                            actor.name.clone(),
                            parent.to_owned(),
                            "lieutenant must report to a captain or colonel",
                        )
                        .into())
                    }
                }
                SERGEANT => {
                    let Some(parent) = actor.reports_to.as_deref() else {
                        return Err(Failure::ParentRequired(
                            actor.name.clone(),
                            actor.role.clone(),
                        )
                        .into());
                    };
                    if find_parent(parent).is_some_and(|seat| seat.role == LIEUTENANT) {
                        Ok(Some(parent.to_owned()))
                    } else {
                        Err(Failure::InvalidParent(
                            actor.name.clone(),
                            parent.to_owned(),
                            "sergeant must report to a lieutenant",
                        )
                        .into())
                    }
                }
                _ => Err(Failure::UnsupportedRank(actor.name.clone(), actor.role.clone()).into()),
            }
        }
    }
}

/// Refuse a former parent acting as holder on a platoon-command request after its subordinate
/// moved to another parent in the current roster.
pub(super) fn check_not_former_parent(
    version: GroupVersion,
    actor: &RosterSeat,
    request: &Request,
    roster: &[RosterSeat],
) -> Result<(), Error> {
    if !version.is_platoon() {
        return Ok(());
    }
    if actor.role == PRIVATE {
        return Err(Failure::PrivateNoSeat.into());
    }
    if actor.role == COLONEL || actor.name == request.asker {
        return Ok(());
    }
    let is_holder = matches!(
        &request.state,
        RequestState::Open { holder: Some(holder) } if holder == &actor.name
    );
    if is_holder
        && let Some(asker_seat) = roster.iter().find(|seat| seat.name == request.asker)
        && !chain(roster, asker_seat).any(|name| name == actor.name)
    {
        return Err(Failure::FormerParent(actor.name.clone(), request.asker.clone()).into());
    }
    Ok(())
}

/// Choose the workspace a new request targets.
///
/// An explicit `all` or a workspace some applied seat belongs to is kept; anything else is
/// refused. With no value the request keeps the asker's own workspace, or `all` without one.
pub(super) fn workspace(
    asker: &RosterSeat,
    roster: &[RosterSeat],
    requested: Option<String>,
) -> Result<String, Error> {
    let Some(requested) = requested else {
        return Ok(asker
            .assigned_workspaces()
            .into_iter()
            .next()
            .unwrap_or_else(|| ALL_WORKSPACES.to_owned()));
    };
    let known = known_workspaces(roster);
    check_workspace(&known, requested)
}

/// Choose the workspaces a new request binds.
///
/// With no `--binds`, the request binds its own target workspace. Each explicit value must be
/// `all` or a workspace some applied seat belongs to; duplicates are dropped in supply order.
pub(super) fn binds(
    roster: &[RosterSeat],
    target_workspace: &str,
    requested: Vec<String>,
) -> Result<Vec<String>, Error> {
    if requested.is_empty() {
        return Ok(vec![target_workspace.to_owned()]);
    }
    let known = known_workspaces(roster);
    let mut result = Vec::with_capacity(requested.len());
    for value in requested {
        let valid = check_workspace(&known, value)?;
        if !result.contains(&valid) {
            result.push(valid);
        }
    }
    Ok(result)
}

fn known_workspaces(roster: &[RosterSeat]) -> BTreeSet<&str> {
    roster
        .iter()
        .flat_map(RosterSeat::assigned_workspace_names)
        .collect()
}

fn check_workspace(known: &BTreeSet<&str>, requested: String) -> Result<String, Error> {
    if requested == ALL_WORKSPACES || known.contains(requested.as_str()) {
        return Ok(requested);
    }
    let names = known
        .iter()
        .map(|name| format!(", `{name}`"))
        .collect::<String>();
    Err(Failure::UnknownWorkspace(requested, names).into())
}

/// Refuse an open on a record that already has a standing ruling, unless `after` names the
/// newest one. `rulings` is newest first.
///
/// Naming a request when nothing stands is invalid input, not a ruling that exists.
pub(super) fn follow_rulings(
    record: &str,
    rulings: &[Request],
    after: Option<&str>,
) -> Result<(), Error> {
    let Some(newest) = rulings.first() else {
        return match after {
            Some(_) => Err(Failure::NoRulingToFollow.into()),
            None => Ok(()),
        };
    };
    if after == Some(newest.id.as_str()) {
        return Ok(());
    }
    Err(Failure::RulingExists {
        record: record.to_owned(),
        id: newest.id.clone(),
        ruling: describe_ruling(newest),
    }
    .into())
}

fn describe_ruling(request: &Request) -> String {
    let RequestState::Settled(settlement) = &request.state else {
        return format!("request `{}`", request.id);
    };
    let text = request
        .options
        .iter()
        .find(|option| option.label == settlement.option)
        .map_or(String::new(), |option| format!(" ({})", option.text));
    let at = settlement
        .at
        .format(&Rfc3339)
        .unwrap_or_else(|_| settlement.at.unix_timestamp().to_string());
    let mut line = format!(
        "request `{}` settled by `{}` with option `{}`{text} at {at}",
        request.id,
        decider(&request.asker, settlement),
        settlement.option,
    );
    if let Some(note) = &settlement.note {
        line.push_str(&format!(", noting {note:?}"));
    }
    line
}

pub(super) fn require_request(id: &str, record: Option<Request>) -> Result<Request, Error> {
    record.ok_or_else(|| Failure::UnknownRequest(id.to_owned()).into())
}

pub(super) fn text<'a>(field: &'static str, value: &'a str) -> Result<&'a str, Error> {
    let value = value.trim();
    if value.is_empty() || value.len() > MAX_TEXT_BYTES || value.chars().any(char::is_control) {
        return Err(Failure::InvalidText(field).into());
    }
    Ok(value)
}

pub(super) fn options(raw: &[String]) -> Result<Vec<RequestOption>, Error> {
    if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&raw.len()) {
        return Err(Failure::InvalidOptions.into());
    }
    let mut options: Vec<RequestOption> = Vec::new();
    for value in raw {
        let (label, body) = value.split_once(':').ok_or(Failure::InvalidOptions)?;
        let label = label.trim();
        if label.len() > MAX_LABEL_BYTES
            || !identifier(label)
            || options.iter().any(|option| option.label == label)
        {
            return Err(Failure::InvalidOptions.into());
        }
        options.push(RequestOption {
            label: label.to_owned(),
            text: text("option", body)?.to_owned(),
        });
    }
    Ok(options)
}

pub(super) fn require_option(options: &[RequestOption], label: &str) -> Result<(), Error> {
    if options.iter().any(|option| option.label == label) {
        return Ok(());
    }
    let labels = options
        .iter()
        .map(|option| option.label.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(Failure::UnknownOption(label.to_owned(), labels).into())
}

/// The top commander of the division/battalion a seat belongs to under `version`.
pub(super) fn commander_of(
    version: GroupVersion,
    seat: &str,
    roster: &[RosterSeat],
) -> Option<String> {
    let rank = match version {
        GroupVersion::Legacy => CHIEF,
        GroupVersion::Platoon => Rank::Colonel.as_str(),
    };
    let mut leaders = roster.iter().filter(|entry| entry.role == rank);
    if let (Some(only), None) = (leaders.next(), leaders.next()) {
        return Some(only.name.clone());
    }
    let entry = roster.iter().find(|entry| entry.name == seat)?;
    if entry.role == rank {
        return Some(entry.name.clone());
    }
    chain(roster, entry).find_map(|name| {
        roster
            .iter()
            .find(|entry| entry.name == name && entry.role == rank)
            .map(|leader| leader.name.clone())
    })
}

/// Whether `workspace` is one of the workspaces `seat` is assigned (`workspace` or `workspaces`).
fn assigned_to(seat: &RosterSeat, workspace: &str) -> bool {
    seat.assigned_workspace_names()
        .any(|name| name == workspace)
}

/// Seats that a settlement envelope for `request` is addressed to, once each, before the join
/// check, under `version`.
pub(super) fn settlement_recipients_for(
    version: GroupVersion,
    request: &Request,
    roster: &[RosterSeat],
) -> Vec<String> {
    let mut recipients = Vec::new();
    let mut push = |name: &str| {
        if !recipients.iter().any(|existing| existing == name) {
            recipients.push(name.to_owned());
        }
    };

    push(&request.asker);

    let bound: &[String] = &request.binds;

    match version {
        GroupVersion::Legacy => {
            for workspace in bound {
                if workspace == ALL_WORKSPACES {
                    for seat in roster.iter().filter(|seat| seat.role == CAPTAIN) {
                        push(&seat.name);
                    }
                    for seat in roster.iter().filter(|seat| seat.role == CHIEF) {
                        push(&seat.name);
                    }
                    continue;
                }

                for seat in roster
                    .iter()
                    .filter(|seat| seat.role == CAPTAIN && assigned_to(seat, workspace))
                {
                    push(&seat.name);
                }

                // A chief's own workspace never places it in its own division: only
                // subordinate seats resolve to their division chief. A lone chief
                // reaches the whole room, so it is mailed for every bound workspace.
                for seat in roster
                    .iter()
                    .filter(|seat| seat.role != CHIEF && assigned_to(seat, workspace))
                {
                    if let Some(chief) = commander_of(GroupVersion::Legacy, &seat.name, roster) {
                        push(&chief);
                    }
                }

                let mut chiefs = roster.iter().filter(|seat| seat.role == CHIEF);
                if let (Some(only), None) = (chiefs.next(), chiefs.next()) {
                    push(&only.name);
                }
            }
        }
        GroupVersion::Platoon => {
            for workspace in bound {
                if workspace == ALL_WORKSPACES {
                    for seat in roster
                        .iter()
                        .filter(|seat| matches!(seat.role.as_str(), LIEUTENANT | CAPTAIN | COLONEL))
                    {
                        push(&seat.name);
                    }
                    continue;
                }

                for seat in roster
                    .iter()
                    .filter(|seat| seat.role == LIEUTENANT && assigned_to(seat, workspace))
                {
                    push(&seat.name);
                }

                // Notify any company captain whose current reporting tree covers this workspace.
                for seat in roster
                    .iter()
                    .filter(|seat| seat.role != COLONEL && assigned_to(seat, workspace))
                {
                    for ancestor in chain(roster, seat) {
                        if let Some(parent) = roster.iter().find(|entry| entry.name == ancestor)
                            && parent.role == CAPTAIN
                        {
                            push(&parent.name);
                        }
                    }
                }

                for seat in roster.iter().filter(|seat| seat.role == COLONEL) {
                    push(&seat.name);
                }
            }
        }
    }

    recipients
}
