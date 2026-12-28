//! Room-scoped requests, advice, delegated settlements and routing.

mod carry;
mod change;
mod list;
mod operator;
mod rule;

use cw_base::Error;
use formation_store::Snapshot;
use formation_store::contract::AuditInput;
use formation_store::contract::roster::Rank;

use crate::Env;
use crate::app::mail;
use crate::composition::Caller;
use crate::runtime;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess, Target};

pub use formation_store::contract::{
    Request, RequestAdvice, RequestOption, RequestSettlement, RequestState, WorkspaceAuthority,
};
pub use rule::{Relay, decider, relay, reopen_relay, reopener};

/// Data supplied when opening a request.
pub struct Open {
    /// Authority class of the decision.
    pub class: String,
    /// Pointer to the task, pull request or other record.
    pub record: String,
    /// One-sentence ask.
    pub ask: String,
    /// Two to four choices supplied as `label: text`.
    pub options: Vec<String>,
    /// Recommended option label.
    pub recommendation: String,
    /// Whether this request is holding up work.
    pub blocking: bool,
    /// Target workspace: `all` or a workspace in the applied roster; absent keeps the asker's own.
    pub workspace: Option<String>,
    /// Workspaces bound by this decision; empty defaults to the target workspace.
    pub binds: Vec<String>,
    /// Option to settle with the caller's own authority, when opening and settling at once.
    pub settle: Option<String>,
    /// The request holding the newest standing ruling on the record, when opening a follow-up.
    pub after: Option<String>,
}

/// Filters applied to a group's requests. A name the group does not know is refused.
pub struct Filter {
    /// Current holder of an open request, or the operator's name in this group.
    pub waiting: Option<String>,
    /// Seat whose settlements to show.
    pub settled_by: Option<String>,
    /// Only decisions a seat recorded as the operator's answer.
    pub relayed: bool,
    /// Inclusive lower bound on activity time, in RFC 3339.
    pub since: Option<String>,
}

/// One write to the room's request records.
pub enum Change {
    /// Open a request.
    Open(Open),
    /// Change a request already in the room.
    Existing {
        /// Request identifier.
        id: String,
        /// Change to the request.
        action: Action,
    },
}

/// A change to a request already in the room.
pub enum Action {
    /// Add advice without changing the current holder or decision.
    Advise {
        /// Recommended option label.
        option: String,
        /// Explanation of the recommendation.
        note: String,
    },
    /// Record a choice under the caller's effective authority.
    Settle {
        /// Chosen option label.
        option: String,
        /// Optional explanation of the choice.
        note: Option<String>,
        /// Admiral chat answer source; absence means delegated settlement or a terminal call.
        source: Option<String>,
    },
    /// Overturn a settlement and return it to the admiral.
    Reopen {
        /// Whether the caller explicitly records the admiral's action.
        admiral: bool,
    },
    /// Move an open request to its holder's parent, or to the admiral.
    Pass {
        /// Optional recommended option label.
        option: Option<String>,
        /// Optional explanation of the recommendation.
        note: Option<String>,
    },
}

/// A request operation.
pub enum Command<'a> {
    /// Change a request and wake an eligible recipient after mail commits.
    Change {
        /// Requested change.
        change: Change,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Carry open requests from a previous room.
    Carry(String),
    /// Read matching requests.
    List(Filter),
    /// Read one request by identifier.
    Show(String),
}

/// Request data returned to a surface.
pub enum Outcome {
    /// A single stored request.
    Record(Box<Request>),
    /// Requests carried from another room.
    List(Vec<Request>),
    /// The requests matching a list query.
    Listing(Listing),
}

/// The requests a list query matched, blocking ones first.
pub struct Listing {
    /// The matching requests.
    pub rows: Vec<Listed>,
    /// Whether the roster has more than one chief, so a request's chief is worth showing.
    pub by_chief: bool,
}

/// A listed request with the chief of its asker's division.
pub struct Listed {
    /// The stored request.
    pub request: Request,
    /// Chief of the asker's division; none when the roster places the asker under no chief.
    pub chief: Option<String>,
}

struct RequestApp<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for RequestApp<'a> {
    type Command = Command<'a>;

    type Outcome = Outcome;

    fn room_access<'cmd>(_: &'cmd Command<'a>) -> RoomAccess<'cmd> {
        RoomAccess::OptionalMember
    }

    fn audit(cmd: &Command<'a>) -> Option<AuditAction> {
        match cmd {
            Command::Change { change, .. } => Some(audit_change(change)),
            Command::Carry(_) => Some(AuditAction::new(
                "request carry",
                [("from", AuditInput::Redacted)],
            )),
            Command::List(_) | Command::Show(_) => None,
        }
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Outcome, Error> {
        match cmd {
            Command::Change { change, queue } => match ctx.target()? {
                Target::Legacy(_) => Err(mail::read_only()),
                Target::Home(home_group) => {
                    if operator::is_operator_change(&home_group.caller, &change) {
                        operator::group_operator_change(ctx, home_group, change, queue)
                    } else {
                        change::run_group(ctx, home_group, change, queue)
                    }
                    .map(|request| Outcome::Record(Box::new(request)))
                }
            },
            Command::Carry(from) => carry::run(ctx, &from).map(Outcome::List),
            Command::List(filter) => match ctx.target()? {
                Target::Legacy(_) => {
                    let snapshot = read_snapshot(ctx)?;
                    list::read(&snapshot, filter).map(Outcome::Listing)
                }
                Target::Home(home_group) => {
                    let home_snap = home_group.home.read()?;
                    let snapshot = home_snap.group(&home_group.group)?;
                    validate_group_reader(&snapshot, &home_group.caller)?;
                    list::read_group(&snapshot, filter).map(Outcome::Listing)
                }
            },
            Command::Show(id) => match ctx.target()? {
                Target::Legacy(_) => {
                    let snapshot = read_snapshot(ctx)?;
                    let request = rule::require_request(&id, snapshot.requests().get(&id)?)?;
                    Ok(Outcome::Record(Box::new(request)))
                }
                Target::Home(home_group) => {
                    let home_snap = home_group.home.read()?;
                    let snapshot = home_snap.group(&home_group.group)?;
                    validate_group_reader(&snapshot, &home_group.caller)?;
                    let request = rule::require_request(&id, snapshot.requests().get(&id)?)?;
                    Ok(Outcome::Record(Box::new(request)))
                }
            },
        }
    }

    fn target(out: &Outcome) -> Option<String> {
        match out {
            Outcome::Record(request) => Some(request.id.clone()),
            Outcome::List(_) | Outcome::Listing(_) => None,
        }
    }
}

/// Run a request operation and hand its typed result to the surface.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<RequestApp<'_>, R>(env, cmd, finish)
}

fn audit_change(change: &Change) -> AuditAction {
    match change {
        Change::Open(open) => {
            let action = AuditAction::new(
                "request open",
                [
                    ("class", AuditInput::Redacted),
                    ("record", AuditInput::Redacted),
                    ("ask", AuditInput::Redacted),
                    ("options", AuditInput::Redacted),
                    ("recommendation", AuditInput::Redacted),
                    ("blocking", AuditInput::Flag(open.blocking)),
                    (
                        "workspace",
                        AuditInput::redacted_if(open.workspace.is_some()),
                    ),
                    ("binds", AuditInput::redacted_if(!open.binds.is_empty())),
                    ("settle", AuditInput::redacted_if(open.settle.is_some())),
                    ("after", AuditInput::redacted_if(open.after.is_some())),
                ],
            );
            // A success means the value matched the newest standing ruling's request id.
            match &open.after {
                Some(after) => {
                    action.confirmed_on_success("after", AuditInput::Request(after.clone()))
                }
                None => action,
            }
        }
        Change::Existing { action, .. } => match action {
            Action::Advise { .. } => AuditAction::new(
                "request advise",
                [
                    ("id", AuditInput::Redacted),
                    ("option", AuditInput::Redacted),
                    ("note", AuditInput::Redacted),
                ],
            ),
            Action::Settle { note, source, .. } => AuditAction::new(
                "request settle",
                [
                    ("id", AuditInput::Redacted),
                    ("option", AuditInput::Redacted),
                    ("note", AuditInput::redacted_if(note.is_some())),
                    ("source", AuditInput::redacted_if(source.is_some())),
                ],
            ),
            Action::Pass { option, note } => AuditAction::new(
                "request pass",
                [
                    ("id", AuditInput::Redacted),
                    ("option", AuditInput::redacted_if(option.is_some())),
                    ("note", AuditInput::redacted_if(note.is_some())),
                ],
            ),
            Action::Reopen { admiral } => AuditAction::new(
                "request reopen",
                [
                    ("id", AuditInput::Redacted),
                    ("admiral", AuditInput::Flag(*admiral)),
                ],
            ),
        },
    }
}

fn read_snapshot(ctx: &Ctx<'_>) -> Result<Snapshot, Error> {
    let room = ctx.mail()?;
    let snapshot = room.store.read_compat()?;
    let roster = super::grant::listed_roster_snapshot(&snapshot)?;
    if let Caller::Explicit(name) = &room.caller
        && !(roster.is_empty() && snapshot.seats().contains(name)?)
    {
        super::grant::find_roster_seat(&roster, name)?;
    }
    Ok(snapshot)
}

fn validate_group_reader(
    snapshot: &formation_store::GroupSnapshot<'_>,
    caller: &Caller,
) -> Result<(), Error> {
    let roster = super::grant::require_roster_group_snapshot(snapshot)?;
    if let Caller::Session(session) = caller
        && snapshot.seats().by_session(session)?.is_none()
    {
        return Err(rule::Failure::UnauthorizedSession(
            "session is not bound to an active seat in this group".to_owned(),
        )
        .into());
    }
    if let Caller::Explicit(name) = caller {
        if name == Rank::Private.as_str() {
            return Err(rule::Failure::PrivateNoSeat.into());
        }
        super::grant::find_roster_seat(&roster, name)?;
    }
    Ok(())
}

// The shared request-list read, usable within a larger room snapshot.
pub(crate) fn list_snapshot(snapshot: &Snapshot) -> Result<Vec<Request>, Error> {
    snapshot.requests().list()
}
