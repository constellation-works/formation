//! Request input rules and read filters.

use cw_base::{Error, Kind};
use formation_store::RosterSeat;
use formation_store::contract::{ADMIRAL, Request, RequestOption, RequestState, identifier};
use std::collections::BTreeSet;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::Filter;
use crate::app::grant::ALL_WORKSPACES;
use crate::app::roster::chain;

const MAX_TEXT_BYTES: usize = 4096;

const MIN_OPTIONS: usize = 2;

const MAX_OPTIONS: usize = 4;

const MAX_LABEL_BYTES: usize = 16;

/// Roles whose requests the chief holds first.
const CHIEF_ROUTED: [&str; 3] = ["captain", "advisor", "aide"];

const CHIEF: &str = "chief";

const CAPTAIN: &str = "captain";

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("pass --as <seat> or join this room from your session before changing a request")]
    SeatRequired,
    #[error("seat `{0}` has not joined this room; run `formation mail join` first")]
    UnjoinedSeat(String),
    #[error("no request {0:?} in this room; use `formation request list` to see ids")]
    UnknownRequest(String),
    #[error("request `{0}` is already settled")]
    Settled(String),
    #[error("seat `{0}` does not hold request `{1}` (holder: {2})")]
    NotHolder(String, String, String),
    #[error("`--{0}` must contain one line of text of at most {MAX_TEXT_BYTES} bytes")]
    InvalidText(&'static str),
    #[error("provide two to four `--option 'label: text'` flags with distinct ASCII labels")]
    InvalidOptions,
    #[error("option {0:?} is unknown; choose one of {1}")]
    UnknownOption(String, String),
    #[error("workspace {0:?} is not in the applied roster; choose `all`{1}")]
    UnknownWorkspace(String, String),
    #[error(
        "room-wide binding `all` cannot be settled by a seat; ask the admiral or open a request naming each bound workspace"
    )]
    RoomWideBinding,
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
    #[error("a joined seat must pass --admiral to reopen a request")]
    AdmiralRequired,
    #[error("`--source` is for a joined seat recording the admiral's chat answer")]
    AdmiralSourceFromTerminal,
    #[error("request `{0}` is not settled")]
    NotSettled(String),
    #[error("the current roster has no chief")]
    NoChief,
    #[error("the current roster has more than one chief ({0}); name one as `reports_to` for `{1}`")]
    AmbiguousChief(String, String),
    #[error("`{0}` reports to `{1}`, which is not a chief seat; a request must go to the chief")]
    ParentNotChief(String, String),
    #[error(
        "`{0}` is a {1} with no `reports_to`, so its request has no holder; \
         set `reports_to` for `{0}` in the roster and retry"
    )]
    ParentRequired(String, String),
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Self {
        let code = match &failure {
            Failure::AdmiralRequired => "admiral_required",
            Failure::AdmiralSourceFromTerminal => "source_from_terminal",
            Failure::NotSettled(_) => "request_not_settled",
            Failure::NoChief => "chief_required",
            Failure::AmbiguousChief(..) => "chief_ambiguous",
            Failure::ParentNotChief(..) => "request_parent_not_chief",
            Failure::ParentRequired(..) => "request_parent_required",
            Failure::SeatRequired => "seat_required",
            Failure::UnjoinedSeat(_) => "unknown_seat",
            Failure::UnknownRequest(_) => "unknown_request",
            Failure::Settled(_) => "request_settled",
            Failure::NotHolder(..) => "request_not_holder",
            Failure::InvalidText(_) => "invalid_request_text",
            Failure::InvalidOptions => "invalid_options",
            Failure::UnknownOption(..) => "unknown_option",
            Failure::UnknownWorkspace(..) => "unknown_workspace",
            Failure::RoomWideBinding => "room_wide_binding",
            Failure::RulingExists { .. } => "ruling_exists",
            Failure::NoRulingToFollow => "invalid_after",
            Failure::NoteRequiresRecommendation => "note_requires_recommendation",
            Failure::InvalidSince(_) => "invalid_since",
        };
        Self::new(Kind::Refused, code, failure)
    }
}

pub(super) struct ListFilter {
    waiting: Option<String>,
    settled_by: Option<String>,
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
            since,
        })
    }

    pub(super) fn matches(&self, request: &Request) -> bool {
        match &request.state {
            RequestState::Open { holder } => {
                if self.settled_by.as_ref().is_some_and(|seat| {
                    !request.overturned.iter().any(|entry| {
                        &entry.seat == seat && self.since.is_none_or(|since| entry.at >= since)
                    })
                }) || self.waiting.as_ref().is_some_and(|name| {
                    if name == ADMIRAL {
                        holder.as_deref().is_some_and(|seat| seat != ADMIRAL)
                    } else {
                        holder.as_deref() != Some(name.as_str())
                    }
                }) {
                    return false;
                }
            }
            RequestState::Settled(settlement) => {
                if self.waiting.is_some()
                    || self.settled_by.as_ref().is_some_and(|seat| {
                        seat != &settlement.seat
                            && !request.overturned.iter().any(|prior| {
                                &prior.seat == seat
                                    && self.since.is_none_or(|since| prior.at >= since)
                            })
                    })
                {
                    return false;
                }
                if self.settled_by.is_some() {
                    return self.settled_by.as_ref().is_some_and(|seat| {
                        (seat == &settlement.seat
                            && self.since.is_none_or(|since| settlement.at >= since))
                            || request.overturned.iter().any(|prior| {
                                seat == &prior.seat
                                    && self.since.is_none_or(|since| prior.at >= since)
                            })
                    });
                }
            }
        }

        self.since.is_none_or(|since| {
            request.updated_at >= since || request.advice.iter().any(|advice| advice.at >= since)
        })
    }
}

/// Pick who holds a request the asker opens.
///
/// A captain, advisor or aide goes to the chief: its explicit parent when that seat is a
/// chief, otherwise the sole chief in the roster. A chief with no parent leaves no holder,
/// which the caller gives to the admiral. Any other seat keeps its parent, and one with no
/// parent is refused: the request would otherwise wait on the admiral without mailing it.
pub(super) fn holder(asker: &RosterSeat, roster: &[RosterSeat]) -> Result<Option<String>, Error> {
    if !CHIEF_ROUTED.contains(&asker.role.as_str()) {
        return match (&asker.reports_to, asker.role.as_str()) {
            (None, role) if role != "chief" => {
                Err(Failure::ParentRequired(asker.name.clone(), asker.role.clone()).into())
            }
            (parent, _) => Ok(parent.clone()),
        };
    }
    let is_chief = |name: &str| {
        roster
            .iter()
            .any(|seat| seat.name == name && seat.role == "chief")
    };
    if let Some(parent) = &asker.reports_to {
        if is_chief(parent) {
            return Ok(Some(parent.clone()));
        }
        return Err(Failure::ParentNotChief(asker.name.clone(), parent.clone()).into());
    }
    let mut chiefs = roster.iter().filter(|seat| seat.role == "chief");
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
        .flat_map(|seat| {
            seat.workspace
                .as_deref()
                .into_iter()
                .chain(seat.workspaces.iter().map(String::as_str))
        })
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
        request.id, settlement.seat, settlement.option,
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

/// The chief of the division a seat belongs to.
///
/// A chief is its own division's chief. Another seat's chief is the first chief up its
/// `reports_to` chain. A room's only chief commands every seat, as request routing does, so a
/// seat the chain does not lead anywhere still has it. With several chiefs a seat outside
/// every division, or no longer in the roster, has none.
pub(super) fn chief_of(seat: &str, roster: &[RosterSeat]) -> Option<String> {
    let mut chiefs = roster.iter().filter(|entry| entry.role == CHIEF);
    if let (Some(only), None) = (chiefs.next(), chiefs.next()) {
        return Some(only.name.clone());
    }
    let entry = roster.iter().find(|entry| entry.name == seat)?;
    if entry.role == CHIEF {
        return Some(entry.name.clone());
    }
    chain(roster, entry).find_map(|name| {
        roster
            .iter()
            .find(|entry| entry.name == name && entry.role == CHIEF)
            .map(|chief| chief.name.clone())
    })
}

/// Whether `workspace` is one of the workspaces `seat` is assigned (`workspace` or `workspaces`).
fn assigned_to(seat: &RosterSeat, workspace: &str) -> bool {
    seat.workspace.as_deref() == Some(workspace) || seat.workspaces.iter().any(|ws| ws == workspace)
}

/// Seats that a settlement envelope for `request` is addressed to, once each, before the join
/// check: the asker, the captain of every bound workspace and the chief of every bound division.
pub(super) fn settlement_recipients(request: &Request, roster: &[RosterSeat]) -> Vec<String> {
    let mut recipients = Vec::new();
    let mut push = |name: &str| {
        if !recipients.iter().any(|existing| existing == name) {
            recipients.push(name.to_owned());
        }
    };

    push(&request.asker);

    let bound: &[String] = if request.binds.is_empty() {
        std::slice::from_ref(&request.workspace)
    } else {
        &request.binds
    };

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
            if let Some(chief) = chief_of(&seat.name, roster) {
                push(&chief);
            }
        }

        let mut chiefs = roster.iter().filter(|seat| seat.role == CHIEF);
        if let (Some(only), None) = (chiefs.next(), chiefs.next()) {
            push(&only.name);
        }
    }

    recipients
}
