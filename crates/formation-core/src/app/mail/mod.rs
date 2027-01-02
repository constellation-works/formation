//! Local seat and inbox operations.

mod ack;
pub mod codex;
pub(crate) mod inbox;
mod join;
mod leave;
mod legacy;
pub(crate) mod log;
pub(super) mod reach;
mod rule;
pub(super) mod send;
mod sent;
mod thread;
mod who;

use cw_base::{Error, Kind};
use formation_store::contract::{ADMIRAL, AuditInput, GENERAL};
use formation_store::{GroupTx, SessionId, Snapshot};
use std::time::Duration;

use crate::Env;
use crate::composition::Caller;
use crate::runtime;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess, Target};

pub use crate::runtime::presence::SeatStatus;
pub use formation_store::contract::{LogMessage, Message, SentMessage};
pub use join::{Scribe, ScribeJoin, ScribeStatus};
pub use reach::Reach;

pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(500);

pub(super) const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// A mail operation.
pub enum Command<'a> {
    /// Register a seat.
    Join {
        /// Formation seat to bind.
        name: String,
        /// Only named joins need to request membership. Discovery already found it.
        scribe: Option<&'a dyn Scribe>,
    },
    /// Give up the calling session's own seat.
    Leave,
    /// List every joined seat.
    Who,
    /// Submit an envelope.
    Send {
        /// Recipient.
        to: String,
        /// Request identifier.
        id: String,
        /// Contents.
        body: String,
        /// Receipt this envelope answers.
        reply_to: Option<i64>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Inspect the inbox with a bounded wait.
    Inbox(Duration),
    /// List the caller's newest sent envelopes, up to the supplied limit.
    Sent(i64),
    /// Read room history.
    Log(LogOptions),
    /// Read one envelope and its thread.
    Show(i64),
    /// Acknowledge these receipts, all or none.
    Ack(Vec<i64>),
}

/// Filters for room history.
pub struct LogOptions {
    /// Seat participating in the envelope.
    pub seat: Option<String>,
    /// Other participating seat.
    pub with: Option<String>,
    /// RFC 3339 lower bound.
    pub since: Option<String>,
    /// Maximum result count.
    pub limit: i64,
    /// Exclude watch mail.
    pub no_watch: bool,
    /// Show full bodies.
    pub full: bool,
    /// Group linked envelopes.
    pub threads: bool,
}

/// A thread's visible envelopes and participants.
pub struct Thread {
    /// Distinct sending and receiving seats, in name order.
    pub seats: Vec<String>,
    /// Matching thread envelopes in receipt order.
    pub messages: Vec<LogMessage>,
}

/// Mail outcomes, independent of CLI presentation.
pub enum Outcome {
    /// Registered seat.
    Joined {
        /// Group identifier that the seat joined.
        group: String,
        /// Seat name that joined the group.
        seat: String,
        /// Committed occupant generation after joining or rebinding.
        generation: u64,
        /// Previous session id when a different session took over the seat.
        replaced_session: Option<String>,
        /// Outcome of the optional Scribe membership.
        scribe: ScribeStatus,
        /// Whether the join bound a host session ID for hook mail delivery.
        session_bound: bool,
    },
    /// The session gave up its seat.
    Left {
        /// Group the session left.
        group: String,
        /// Seat it held.
        seat: String,
    },
    /// Every joined seat, ordered by name.
    Seats(Vec<SeatMailbox>),
    /// A stored envelope.
    Sent {
        /// Request identifier.
        id: String,
        /// Durable receipt.
        receipt: i64,
        /// Whether the recipient was active within the presence window.
        held: bool,
        /// When the recipient will read it, or `None` for `general`, who has no presence.
        recipient: Option<Reach>,
        /// When the recipient was last active, as RFC 3339 UTC, if it ever was.
        seen: Option<String>,
    },
    /// Pending envelopes.
    Inbox {
        /// Seat whose mailbox was read, the recipient of every envelope.
        seat: String,
        /// Pending envelopes, oldest first.
        messages: Vec<Message>,
    },
    /// Sent envelopes and the total before applying the limit.
    SentHistory {
        /// Matching envelopes in newest-first order.
        messages: Vec<SentMessage>,
        /// Number of sent envelopes.
        total: i64,
    },
    /// Room history and body presentation.
    Log {
        /// Matching envelopes.
        messages: Vec<LogMessage>,
        /// Whether to render complete bodies.
        full: bool,
    },
    /// Linked groups in the room history.
    Threads {
        /// Matching groups, newest first.
        threads: Vec<Thread>,
        /// Number of groups before the limit.
        total: usize,
        /// Whether to render complete bodies.
        full: bool,
    },
    /// One envelope and its visible thread.
    Show {
        /// Position of the requested envelope within its thread.
        selected: usize,
        /// Visible envelopes, in receipt order.
        thread: Vec<LogMessage>,
    },
    /// Handled receipt.
    Ack(Vec<i64>),
}

/// One joined seat as `mail who` lists it.
#[derive(serde::Serialize)]
pub struct SeatMailbox {
    /// Local diagnostic input, separate from reach and mailbox state.
    #[serde(skip)]
    pub codex: bool,
    /// Its mailbox counts and presence.
    #[serde(flatten)]
    pub status: SeatStatus,
    /// When the seat will read new mail, or `None` for `general`, who has no presence.
    pub recipient_state: Option<Reach>,
}

#[derive(Clone, Copy)]
pub(super) enum SeatRef<'a> {
    /// The admiral, from a terminal. The seat exists in every room and has no presence.
    Admiral,
    Name(&'a str),
    Session(&'a SessionId),
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refusal(String);

struct Mail<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for Mail<'a> {
    type Command = Command<'a>;

    type Outcome = Outcome;

    fn preflight(cmd: &Command<'a>) -> Result<(), Error> {
        if let Command::Join { name, .. } = cmd {
            rule::name(name)?;
            rule::unreserved(name)?;
        }
        Ok(())
    }

    fn room_access<'cmd>(cmd: &'cmd Command<'a>) -> RoomAccess<'cmd> {
        match cmd {
            Command::Join { name, .. } => RoomAccess::Join(name),
            Command::Leave
            | Command::Who
            | Command::Send { .. }
            | Command::Inbox(_)
            | Command::Sent(_)
            | Command::Ack(_) => RoomAccess::Member,
            // Resolve membership inside the history snapshot, without opening a second reader.
            Command::Log(_) | Command::Show(_) => RoomAccess::OptionalMember,
        }
    }

    fn audit(cmd: &Command<'a>) -> Option<AuditAction> {
        match cmd {
            Command::Join { .. } => Some(AuditAction::new(
                "mail join",
                [("seat", AuditInput::Redacted)],
            )),
            Command::Leave => Some(AuditAction::new("mail leave", [])),
            Command::Ack(receipts) => Some(match receipts.as_slice() {
                [receipt] => {
                    AuditAction::new("mail ack", [("receipt", AuditInput::Integer(*receipt))])
                }
                _ => AuditAction::new(
                    "mail ack",
                    [(
                        "receipts",
                        AuditInput::Labels(receipts.iter().map(i64::to_string).collect()),
                    )],
                ),
            }),
            Command::Send { reply_to, .. } => Some(AuditAction::new(
                "mail send",
                [
                    ("to", AuditInput::Redacted),
                    ("id", AuditInput::Redacted),
                    ("body", AuditInput::Redacted),
                    (
                        "reply_to",
                        reply_to.map_or(AuditInput::Absent, AuditInput::Integer),
                    ),
                ],
            )),
            Command::Who
            | Command::Inbox(_)
            | Command::Sent(_)
            | Command::Log(_)
            | Command::Show(_) => None,
        }
    }

    /// `who` and `inbox` write for every caller (a seat's heartbeat, the admiral's audit event).
    /// `sent` only reports, so it writes nothing for anyone (STD-01 R31).
    fn admiral_audit(cmd: &Command<'a>) -> Option<AuditAction> {
        match cmd {
            Command::Who => Some(AuditAction::new("mail who", [])),
            Command::Inbox(wait) => Some(AuditAction::new(
                "mail inbox",
                [("wait", AuditInput::Duration(*wait))],
            )),
            Command::Join { .. }
            | Command::Leave
            | Command::Ack(_)
            | Command::Send { .. }
            | Command::Sent(_)
            | Command::Log(_)
            | Command::Show(_) => Self::audit(cmd),
        }
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Outcome, Error> {
        let now = (ctx.clock)().unix_timestamp();

        if let Command::Join { name, scribe } = cmd {
            if let Some(home_join) = &ctx.home_join {
                return join::run(home_join, ctx.env, name, scribe, now);
            }
            return Err(missing_context());
        }

        match ctx.target()? {
            Target::Legacy(mail) => {
                if matches!(cmd, Command::Leave | Command::Send { .. } | Command::Ack(_)) {
                    return Err(runtime::legacy_read_only());
                }
                let seat = caller_to_seat_ref(&mail.caller)?;
                let snapshot = mail.store.read_compat()?;
                match cmd {
                    Command::Join { .. }
                    | Command::Leave
                    | Command::Send { .. }
                    | Command::Ack(_) => Err(missing_context()),
                    Command::Who => legacy::who(&snapshot, seat, now),
                    Command::Inbox(_) => legacy::inbox(&snapshot, seat),
                    Command::Sent(limit) => sent::run(&snapshot, seat, limit),
                    Command::Log(options) => log::run(&snapshot, seat, options),
                    Command::Show(receipt) => log::show(&snapshot, seat, receipt),
                }
            }
            Target::Home(home_group) => {
                let seat = caller_to_seat_ref(&home_group.caller)?;
                match cmd {
                    Command::Join { .. } => Err(missing_context()),
                    Command::Leave => leave::run(&home_group.home, &home_group.group, seat, now),
                    Command::Who => who::run(&home_group.home, &home_group.group, seat, now),
                    Command::Send {
                        to,
                        id,
                        body,
                        reply_to,
                        queue,
                    } => {
                        let draft = send::Draft {
                            to: &to,
                            id,
                            body: &body,
                            reply_to,
                        };
                        let (outcome, inserted) =
                            send::commit(&home_group.home, &home_group.group, seat, now, draft)?;
                        if inserted && to != GENERAL {
                            super::wake::after_commit(ctx, &to, queue);
                        }
                        Ok(outcome)
                    }
                    Command::Inbox(wait) => {
                        inbox::run(ctx, &home_group.home, &home_group.group, seat, wait)
                    }
                    Command::Sent(limit) => {
                        sent::run_group(&home_group.home, &home_group.group, seat, limit)
                    }
                    Command::Log(options) => {
                        log::run_group(&home_group.home, &home_group.group, seat, options)
                    }
                    Command::Show(receipt) => {
                        log::show_group(&home_group.home, &home_group.group, seat, receipt)
                    }
                    Command::Ack(receipts) => {
                        ack::run(&home_group.home, &home_group.group, seat, now, receipts)
                    }
                }
            }
        }
    }

    fn target(out: &Outcome) -> Option<String> {
        match out {
            Outcome::Sent { receipt, .. } => Some(receipt.to_string()),
            Outcome::Left { seat, .. } => Some(seat.clone()),
            Outcome::Ack(receipts) => match receipts.as_slice() {
                [receipt] => Some(receipt.to_string()),
                _ => None,
            },
            Outcome::Joined { .. }
            | Outcome::Seats(_)
            | Outcome::Inbox { .. }
            | Outcome::SentHistory { .. }
            | Outcome::Log { .. }
            | Outcome::Threads { .. }
            | Outcome::Show { .. } => None,
        }
    }
}

/// Run one mail operation and hand its typed outcome to the surface.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<Mail<'_>, R>(env, cmd, finish)
}

fn missing_context() -> Error {
    Error::new(
        Kind::Internal,
        "missing_context",
        std::io::Error::other("mail context unavailable"),
    )
}

fn refused(code: &'static str, message: impl Into<String>) -> Error {
    Error::new(Kind::Refused, code, Refusal(message.into()))
}

fn caller_to_seat_ref(caller: &Caller) -> Result<SeatRef<'_>, Error> {
    match caller {
        Caller::Admiral => Ok(SeatRef::Admiral),
        Caller::Explicit(name) => Ok(SeatRef::Name(name)),
        Caller::Session(session) => Ok(SeatRef::Session(session)),
        Caller::None => Err(refused(
            "seat_required",
            "seat required: pass --as <seat> or join this group from your session",
        )),
    }
}

/// Resolve the caller's seat without renewing its presence.
fn read_seat(snapshot: &Snapshot, caller: SeatRef<'_>) -> Result<String, Error> {
    match caller {
        SeatRef::Admiral => Ok(ADMIRAL.to_owned()),
        SeatRef::Name(name) if snapshot.seats().contains(name)? => Ok(name.to_owned()),
        SeatRef::Name(_) => Err(refused("unknown_seat", "seat never joined this group")),
        SeatRef::Session(session) => snapshot.seats().by_session(session)?.ok_or_else(|| {
            refused(
                "seat_required",
                "seat required: pass --as <seat> or join this group from your session",
            )
        }),
    }
}

/// Resolve the caller's active seat inside a versioned group transaction and renew its presence.
fn touch_group(tx: &GroupTx<'_>, caller: SeatRef<'_>, now: i64) -> Result<String, Error> {
    touch_group_with_generation(tx, caller, now).map(|(seat, _)| seat)
}

/// Resolve the caller's active seat and verified occupant generation inside a versioned group.
fn touch_group_with_generation(
    tx: &GroupTx<'_>,
    caller: SeatRef<'_>,
    now: i64,
) -> Result<(String, Option<u64>), Error> {
    match caller {
        SeatRef::Admiral => Ok((GENERAL.to_owned(), None)),
        SeatRef::Name(name) => {
            if tx.seats().touch(name, now)? {
                Ok((name.to_owned(), None))
            } else if tx
                .seats()
                .get(name)?
                .is_some_and(|state| state.retired_at.is_some())
            {
                Err(refused(
                    "unknown_seat",
                    runtime::retired_seat_refusal(name, tx.group_id()),
                ))
            } else {
                Err(refused(
                    "unknown_seat",
                    format!(
                        "seat `{name}` is not an active seat in group `{group}`; \
                         run `formation mail join {name} --group {group}` \
                         from the seat's session first",
                        group = tx.group_id(),
                    ),
                ))
            }
        }
        SeatRef::Session(session) => {
            let Some(seat) = tx.seats().by_session(session)? else {
                return Err(refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ));
            };
            let Some(state) = tx.seats().get(&seat)? else {
                return Err(refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ));
            };
            if !tx
                .seats()
                .touch_session_for_generation(&seat, state.generation, session, now)?
            {
                return Err(refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ));
            }
            Ok((seat, Some(state.generation)))
        }
    }
}

#[cfg(test)]
mod tests;
