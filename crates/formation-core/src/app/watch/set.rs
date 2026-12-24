//! Manage and list the room's watch set, and stop its reader.

use formation_store::Snapshot;
use formation_store::contract::{
    AuditInput, GENERAL, NewWatch, WatchEntry, WatchLeaseStatus, WatchParticipant, WatchState,
    rfc3339,
};
use std::time::Duration;

use super::room::{self, Room, RoomTx};
use super::{Error, SeatRef, refused, rule};
use crate::Env;
use crate::runtime;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess};

/// A watch set operation.
pub enum Command<'a> {
    /// Add a watch, or replace the one with this recipient and name.
    Add {
        /// Watch name.
        name: String,
        /// Joined recipient seat; the calling seat when absent.
        to: Option<String>,
        /// Interval between reads (minimum 10 seconds).
        every: Duration,
        /// Command words: one word is shell text, several are quoted into one command line.
        command: Vec<String>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Drop a watch and its remembered fingerprints.
    Remove {
        /// Watch name.
        name: String,
        /// Joined recipient seat; the calling seat when absent.
        to: Option<String>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Keep a watch but stop reading it.
    Pause {
        /// Watch name.
        name: String,
        /// Joined recipient seat; the calling seat when absent.
        to: Option<String>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// Read a paused watch again.
    Resume {
        /// Watch name.
        name: String,
        /// Joined recipient seat; the calling seat when absent.
        to: Option<String>,
        /// Queue a fixed wake for an idle Codex session.
        queue: &'a dyn Fn(&str) -> bool,
    },
    /// List the room's watches.
    List,
    /// Stop all reader invocations for the room.
    Stop,
}

/// The state of the process that reads the set.
#[derive(serde::Serialize)]
pub struct Reader {
    /// Lease holder, when it is live.
    pub active: Option<Participant>,
    /// Live standbys, in registration order.
    pub standbys: Vec<Participant>,
    /// When the room stopped being read, as RFC 3339 UTC, if known.
    pub since: Option<String>,
    /// Whether the room was deliberately stopped.
    pub stopped: bool,
}

/// One live reader or standby.
#[derive(serde::Serialize)]
pub struct Participant {
    /// Seat that started the process.
    pub seat: String,
    /// Display PID.
    pub pid: u32,
    /// Last heartbeat, as RFC 3339 UTC.
    pub last_beat: Option<String>,
}

/// One watch as listed.
pub struct Entry {
    /// Watch name.
    pub name: String,
    /// Recipient seat.
    pub to: String,
    /// Command run through `sh -c`.
    pub command: String,
    /// Working directory the command runs in.
    pub cwd: String,
    /// Seconds between reads.
    pub every: i64,
    /// Whether the reader runs it.
    pub state: WatchState,
    /// Seat that set the watch.
    pub added_by: String,
    /// When it was set, as RFC 3339 UTC.
    pub added_at: Option<String>,
    /// When the reader last read it, as RFC 3339 UTC, or `None` when it has not.
    pub last_read: Option<String>,
    /// What the last read found, or `None` when there has been none.
    pub last_result: Option<String>,
    /// Fingerprints remembered for the watch.
    pub sent: i64,
}

/// Watch set outcomes, independent of CLI presentation.
pub enum Outcome {
    /// A watch was added or replaced.
    Added {
        /// Watch name.
        name: String,
        /// Recipient seat.
        to: String,
        /// Whether an existing watch was replaced.
        replaced: bool,
        /// Seconds between reads.
        every: u64,
        /// Command run through `sh -c`.
        command: String,
        /// Working directory the command runs in.
        cwd: String,
    },
    /// A watch was dropped.
    Removed {
        /// Watch name.
        name: String,
        /// Recipient seat.
        to: String,
        /// Fingerprints forgotten with it.
        forgotten: usize,
    },
    /// A watch was paused or resumed.
    State {
        /// Watch name.
        name: String,
        /// Recipient seat.
        to: String,
        /// The state the watch is now in.
        state: WatchState,
        /// Whether the call changed it.
        changed: bool,
    },
    /// The room's watches, ordered by name and then recipient.
    Listed {
        /// Who reads the set.
        reader: Reader,
        /// The watches.
        watches: Vec<Entry>,
    },
    /// The room was marked stopped.
    Stopped {
        /// Room whose reader and standbys were stopped.
        room: String,
    },
}

struct Set<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for Set<'a> {
    type Command = Command<'a>;

    type Outcome = Outcome;

    fn preflight(cmd: &Command<'a>) -> Result<(), Error> {
        match cmd {
            Command::Add {
                name,
                to,
                every,
                command,
                ..
            } => {
                rule::watch_name(name)?;
                rule::every(*every)?;
                if let Some(to) = to {
                    rule::seat_name(to)?;
                }
                rule::watch_command(command)?;
            }
            Command::Remove { name, to, .. }
            | Command::Pause { name, to, .. }
            | Command::Resume { name, to, .. } => {
                rule::watch_name(name)?;
                if let Some(to) = to {
                    rule::seat_name(to)?;
                }
            }
            Command::List | Command::Stop => {}
        }
        Ok(())
    }

    fn room_access<'cmd>(_: &'cmd Command<'a>) -> RoomAccess<'cmd> {
        RoomAccess::Member
    }

    fn audit(cmd: &Command<'a>) -> Option<AuditAction> {
        match cmd {
            Command::Add { to, every, .. } => Some(AuditAction::new(
                "watch add",
                [
                    ("name", AuditInput::Redacted),
                    ("to", AuditInput::redacted_if(to.is_some())),
                    ("every", AuditInput::Duration(*every)),
                    ("command", AuditInput::Redacted),
                ],
            )),
            Command::Remove { to, .. } => Some(audit_watch_target("watch remove", to.is_some())),
            Command::Pause { to, .. } => Some(audit_watch_target("watch pause", to.is_some())),
            Command::Resume { to, .. } => Some(audit_watch_target("watch resume", to.is_some())),
            Command::List => None,
            Command::Stop => Some(AuditAction::new("watch stop", [])),
        }
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Outcome, Error> {
        let (room, seat) = room::resolve(ctx)?;
        let room = &room;
        let now = (ctx.clock)().unix_timestamp();
        match cmd {
            Command::Add {
                name,
                to,
                every,
                command,
                queue,
            } => edit(ctx, room, queue, |tx| {
                add(
                    tx,
                    seat,
                    now,
                    &Request {
                        name,
                        to,
                        every,
                        command: rule::watch_command(&command)?,
                        cwd: rule::watch_cwd(ctx.cwd)?.to_owned(),
                    },
                )
            }),
            Command::Remove { name, to, queue } => {
                edit(ctx, room, queue, |tx| remove(tx, seat, now, &name, to))
            }
            Command::Pause { name, to, queue } => edit(ctx, room, queue, |tx| {
                set_state(tx, seat, now, &name, to, WatchState::Paused)
            }),
            Command::Resume { name, to, queue } => edit(ctx, room, queue, |tx| {
                set_state(tx, seat, now, &name, to, WatchState::On)
            }),
            Command::List => list(room, seat, now),
            Command::Stop => room.write(|tx| {
                if !matches!(seat, SeatRef::Admiral) {
                    tx.occupant(seat)?;
                }
                tx.stop((ctx.clock)().unix_timestamp())?;
                Ok(Outcome::Stopped {
                    room: room.name().to_owned(),
                })
            }),
        }
    }
}

/// An edit's outcome and the seats that were told about it.
type Edited = (Outcome, Vec<String>);

struct Request {
    name: String,
    to: Option<String>,
    every: Duration,
    command: String,
    cwd: String,
}

impl Request {
    /// Whether `caller` adding this again leaves `watch` as it was.
    fn repeats(&self, watch: &WatchEntry, caller: &str) -> bool {
        watch.state == WatchState::On
            && watch.added_by == caller
            && watch.command == self.command
            && watch.cwd == self.cwd
            && u64::try_from(watch.every) == Ok(self.every.as_secs())
    }
}

/// Run a watch set operation and hand its typed outcome to the CLI surface.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<Set<'_>, R>(env, cmd, finish)
}

fn audit_watch_target(command: &'static str, has_recipient: bool) -> AuditAction {
    AuditAction::new(
        command,
        [
            ("name", AuditInput::Redacted),
            ("to", AuditInput::redacted_if(has_recipient)),
        ],
    )
}

/// Commit one edit of the set, then wake the seats it told.
fn edit(
    ctx: &Ctx<'_>,
    room: &Room<'_>,
    queue: &dyn Fn(&str) -> bool,
    apply: impl FnOnce(&RoomTx<'_, '_>) -> Result<Edited, Error>,
) -> Result<Outcome, Error> {
    let (outcome, told) = room.write(apply)?;
    for seat in &told {
        crate::app::wake::after_commit(ctx, seat, queue);
    }
    Ok(outcome)
}

/// Mail the seat that receives `watch` and the seat that added it, unless `caller` is that seat.
///
/// The operator is not told: only the colonel mails `general`.
fn tell_owners(
    tx: &RoomTx<'_, '_>,
    caller: &str,
    watch: &WatchEntry,
    now: i64,
    act: &str,
) -> Result<Vec<String>, Error> {
    let body = format!(
        "{caller} {act} the watch {}, which mails {}.",
        watch.name, watch.recipient
    );
    let mut told: Vec<String> = Vec::new();
    for owner in [&watch.recipient, &watch.added_by] {
        if owner == caller || owner == GENERAL || told.contains(owner) || !tx.active(owner)? {
            continue;
        }
        let mut sequence = tx.next_receipt()?;
        tx.deliver(caller, owner, &mut sequence, &body, now)?;
        told.push(owner.clone());
    }
    Ok(told)
}

fn find(tx: &RoomTx<'_, '_>, recipient: &str, name: &str) -> Result<Option<WatchEntry>, Error> {
    Ok(tx
        .watches()?
        .into_iter()
        .find(|watch| watch.recipient == recipient && watch.name == name))
}

fn add(
    tx: &RoomTx<'_, '_>,
    seat: SeatRef<'_>,
    now: i64,
    request: &Request,
) -> Result<Edited, Error> {
    let every = request.every.as_secs();
    let stored_every =
        i64::try_from(every).map_err(|_| refused("invalid_interval", "--every is too large"))?;
    let caller = tx.occupant(seat)?.seat;
    let recipient = tx.recipient(&caller, request.to.clone())?;
    // Removing an operator's watch stays open to the operator's terminal.
    tx.ensure_may_reach(&recipient, &caller)?;
    let prior = find(tx, &recipient, &request.name)?;
    let replaced = tx.put(&NewWatch {
        recipient: &recipient,
        name: &request.name,
        command: &request.command,
        cwd: &request.cwd,
        every: stored_every,
        added_by: &caller,
        added_at: now,
    })?;
    let told = match &prior {
        Some(watch) if !request.repeats(watch, &caller) => {
            tell_owners(tx, &caller, watch, now, "replaced")?
        }
        _ => Vec::new(),
    };
    Ok((
        Outcome::Added {
            name: request.name.clone(),
            to: recipient,
            replaced,
            every,
            command: request.command.clone(),
            cwd: request.cwd.clone(),
        },
        told,
    ))
}

fn remove(
    tx: &RoomTx<'_, '_>,
    seat: SeatRef<'_>,
    now: i64,
    name: &str,
    to: Option<String>,
) -> Result<Edited, Error> {
    let (caller, recipient) = match (seat, &to) {
        (SeatRef::Admiral, Some(_)) => (GENERAL.to_owned(), tx.recipient("", to)?),
        _ => {
            let caller = tx.occupant(seat)?.seat;
            let recipient = tx.recipient(&caller, to)?;
            (caller, recipient)
        }
    };
    let watch = find(tx, &recipient, name)?.ok_or_else(|| unknown_watch(&recipient, name))?;
    let forgotten = tx
        .remove(&recipient, name)?
        .ok_or_else(|| unknown_watch(&recipient, name))?;
    // Clearing up is no news: a paused watch read nothing, and `watch stop` ended all reading.
    let was_read = watch.state == WatchState::On && !tx.reading_stopped(now)?;
    let told = if was_read {
        tell_owners(tx, &caller, &watch, now, "removed")?
    } else {
        Vec::new()
    };
    Ok((
        Outcome::Removed {
            name: name.to_owned(),
            to: recipient,
            forgotten,
        },
        told,
    ))
}

fn set_state(
    tx: &RoomTx<'_, '_>,
    seat: SeatRef<'_>,
    now: i64,
    name: &str,
    to: Option<String>,
    state: WatchState,
) -> Result<Edited, Error> {
    let caller = tx.occupant(seat)?.seat;
    let recipient = tx.recipient(&caller, to)?;
    let watch = find(tx, &recipient, name)?.ok_or_else(|| unknown_watch(&recipient, name))?;
    let changed = tx
        .set_state(&recipient, name, state)?
        .ok_or_else(|| unknown_watch(&recipient, name))?;
    let act = match state {
        WatchState::Paused => "paused",
        WatchState::On => "resumed",
    };
    let told = if changed {
        tell_owners(tx, &caller, &watch, now, act)?
    } else {
        Vec::new()
    };
    Ok((
        Outcome::State {
            name: name.to_owned(),
            to: recipient,
            state,
            changed,
        },
        told,
    ))
}

fn list(room: &Room<'_>, seat: SeatRef<'_>, now: i64) -> Result<Outcome, Error> {
    room.read(|view| {
        if !matches!(seat, SeatRef::Admiral) {
            view.occupant(seat)?;
        }
        Ok(Outcome::Listed {
            reader: reader(view.readers(now)?, now),
            watches: view.watches()?.into_iter().map(entry).collect(),
        })
    })
}

pub(crate) fn reader(readers: WatchLeaseStatus, now: i64) -> Reader {
    let mut since = readers.stopped_at.or(readers.released_at);
    let active = readers.reader.and_then(|reader| {
        if reader.expires_at > now {
            Some(participant(reader))
        } else {
            since = Some(reader.expires_at);
            None
        }
    });
    Reader {
        active,
        standbys: readers.standbys.into_iter().map(participant).collect(),
        since: since.and_then(rfc3339),
        stopped: readers.stopped_at.is_some(),
    }
}

fn participant(entry: WatchParticipant) -> Participant {
    Participant {
        seat: entry.seat,
        pid: entry.pid,
        last_beat: rfc3339(entry.heartbeat),
    }
}

fn entry(watch: WatchEntry) -> Entry {
    Entry {
        name: watch.name,
        to: watch.recipient,
        command: watch.command,
        cwd: watch.cwd,
        every: watch.every,
        state: watch.state,
        added_by: watch.added_by,
        added_at: rfc3339(watch.added_at),
        last_read: watch.last_read.and_then(rfc3339),
        last_result: watch.last_result,
        sent: watch.remembered,
    }
}

fn unknown_watch(recipient: &str, name: &str) -> Error {
    refused(
        "unknown_watch",
        format!("no watch `{name}` for {recipient}; run `formation watch list` to see the set"),
    )
}

// Shared reader and enabled-watch view for a room snapshot.
pub(crate) fn reader_snapshot(snapshot: &Snapshot, now: i64) -> Result<Reader, Error> {
    Ok(reader(snapshot.watch().readers(now)?, now))
}

pub(crate) fn enabled_count(snapshot: &Snapshot) -> Result<usize, Error> {
    Ok(snapshot
        .watch()
        .list()?
        .iter()
        .filter(|watch| watch.state == WatchState::On)
        .count())
}
