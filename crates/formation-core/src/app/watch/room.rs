//! One watch interface over a legacy room and a version 2 group.
//!
//! Both stores hold the same watch, lease and message records. What differs is who the caller is,
//! who may receive a watch, and that a group seat has occupant generations: a reader or a wait
//! belongs to the occupant that started it and ends when that seat is handed off or retired.

use formation_store::contract::{
    ADMIRAL, GENERAL, GroupLifecycle, GroupSeatState, NewWatch, WatchEntry, WatchHandover,
    WatchLeaseStatus, WatchRole, WatchState,
};
use formation_store::{GroupId, GroupSnapshot, GroupTx, HomeStore, Snapshot, Store, Tx};

use super::{Ctx, Error, SeatRef, caller_ref, refused};
use crate::app::mail::send::{
    only_the_chief, only_the_colonel, unknown_group_recipient, unknown_recipient,
};
use crate::runtime::{Target, reserve_envelope_id, reserve_group_envelope_id};

/// Run one expression against whichever store is behind the view.
macro_rules! each {
    ($view:expr, $inner:ident => $body:expr) => {
        match $view {
            Self::Legacy($inner) => $body,
            Self::Group($inner) => $body,
        }
    };
}

/// The room or group whose watches a command works on.
#[derive(Clone, Copy)]
pub(super) enum Room<'a> {
    Legacy {
        store: &'a Store,
        name: &'a str,
    },
    Group {
        home: &'a HomeStore,
        id: &'a GroupId,
    },
}

impl Room<'_> {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Legacy { name, .. } => name,
            Self::Group { id, .. } => id.as_str(),
        }
    }

    pub(super) fn read<T>(
        &self,
        apply: impl FnOnce(&View<'_, '_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        match self {
            Self::Legacy { store, .. } => apply(&View::Legacy(&store.read_compat()?)),
            Self::Group { home, id } => {
                let snapshot = home.read()?;
                let group = snapshot.group(id)?;
                apply(&View::Group(&group))
            }
        }
    }

    pub(super) fn write<T>(
        &self,
        apply: impl FnOnce(&RoomTx<'_, '_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        match self {
            Self::Legacy { store, .. } => store.write(|tx| apply(&RoomTx::Legacy(tx))),
            Self::Group { home, id } => home.write_group(id, |tx| apply(&RoomTx::Group(tx))),
        }
    }

    /// Write as [`Self::write`] does, except that a closed room or group yields `None` and is not
    /// written.
    ///
    /// The lifecycle is read inside the write transaction, so a concurrent close cannot land
    /// between the check and the write. The store checks a legacy room the same way.
    pub(super) fn write_unless_closed_group<T>(
        &self,
        apply: impl FnOnce(&RoomTx<'_, '_>) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        match self {
            Self::Legacy { .. } => match self.write(apply) {
                Err(error) if error.code() == "room_closed" => Ok(None),
                written => written.map(Some),
            },
            Self::Group { home, id } => home.write(|tx| {
                let closed = tx
                    .groups()
                    .get(id)?
                    .is_some_and(|record| matches!(record.lifecycle, GroupLifecycle::Closed(_)));
                if closed {
                    return Ok(None);
                }
                apply(&RoomTx::Group(&tx.group(id)?)).map(Some)
            }),
        }
    }

    pub(super) fn closed_error(&self) -> Error {
        match self {
            Self::Legacy { name, .. } => refused("room_closed", format!("room {name} is closed")),
            Self::Group { id, .. } => refused("group_state", format!("group {id} is closed")),
        }
    }
}

/// The seat behind a command and, in a group, the occupant generation that ran it.
pub(super) struct Occupant {
    pub(super) seat: String,
    generation: Option<u64>,
}

/// A read snapshot of the room or group.
pub(super) enum View<'v, 'c> {
    Legacy(&'v Snapshot),
    Group(&'v GroupSnapshot<'c>),
}

impl View<'_, '_> {
    pub(super) fn closed(&self) -> Result<bool, Error> {
        match self {
            Self::Legacy(snapshot) => Ok(snapshot.closure()?.is_some()),
            Self::Group(group) => Ok(matches!(
                group.record().lifecycle,
                GroupLifecycle::Closed(_)
            )),
        }
    }

    pub(super) fn occupant(&self, seat: SeatRef<'_>) -> Result<Occupant, Error> {
        match (self, seat) {
            (_, SeatRef::Admiral) => Err(seat_required()),
            (Self::Legacy(snapshot), SeatRef::Name(name)) => {
                named(name, snapshot.seats().contains(name)?)
            }
            (Self::Legacy(snapshot), SeatRef::Session(session)) => {
                legacy_session(snapshot.seats().by_session(session)?)
            }
            (Self::Group(group), SeatRef::Name(name)) => occupied(group.seats().get(name)?),
            (Self::Group(group), SeatRef::Session(session)) => {
                let name = group.seats().by_session(session)?.ok_or_else(unbound)?;
                occupied(group.seats().get(&name)?)
            }
        }
    }

    /// Whether `occupant` still holds its seat.
    pub(super) fn current(&self, occupant: &Occupant) -> Result<bool, Error> {
        match self {
            Self::Legacy(snapshot) => snapshot.seats().contains(&occupant.seat),
            Self::Group(group) => Ok(holds(group.seats().get(&occupant.seat)?, occupant)),
        }
    }

    pub(super) fn readers(&self, now: i64) -> Result<WatchLeaseStatus, Error> {
        each!(self, view => view.watch().readers(now))
    }

    pub(super) fn holds_lease(&self, id: i64, now: i64) -> Result<bool, Error> {
        each!(self, view => view.watch().holds_lease(id, now))
    }

    pub(super) fn watches(&self) -> Result<Vec<WatchEntry>, Error> {
        each!(self, view => view.watch().list())
    }
}

/// A write transaction on the room or group.
pub(super) enum RoomTx<'t, 'c> {
    Legacy(&'t Tx<'c>),
    Group(&'t GroupTx<'c>),
}

impl RoomTx<'_, '_> {
    /// Refuse a closed legacy room. A group refuses the write transaction itself once closed.
    pub(super) fn ensure_open(&self, room: &Room<'_>) -> Result<(), Error> {
        match self {
            Self::Legacy(tx) if tx.closure()?.is_some() => Err(room.closed_error()),
            Self::Legacy(_) | Self::Group(_) => Ok(()),
        }
    }

    pub(super) fn occupant(&self, seat: SeatRef<'_>) -> Result<Occupant, Error> {
        match (self, seat) {
            (_, SeatRef::Admiral) => Err(seat_required()),
            (Self::Legacy(tx), SeatRef::Name(name)) => {
                named(name, tx.seats().seen(name)?.is_some())
            }
            (Self::Legacy(tx), SeatRef::Session(session)) => {
                legacy_session(tx.seats().by_session(session)?)
            }
            (Self::Group(tx), SeatRef::Name(name)) => occupied(tx.seats().get(name)?),
            (Self::Group(tx), SeatRef::Session(session)) => {
                let name = tx.seats().by_session(session)?.ok_or_else(unbound)?;
                occupied(tx.seats().get(&name)?)
            }
        }
    }

    /// Refuse an occupant that has been handed off or retired since it started.
    pub(super) fn ensure_current(&self, occupant: &Occupant) -> Result<(), Error> {
        match self {
            Self::Legacy(tx) if tx.seats().seen(&occupant.seat)?.is_none() => Err(not_joined()),
            Self::Legacy(_) => Ok(()),
            Self::Group(tx) if holds(tx.seats().get(&occupant.seat)?, occupant) => Ok(()),
            Self::Group(_) => Err(superseded(&occupant.seat)),
        }
    }

    /// The seat `to` names, or `caller` when it is absent.
    pub(super) fn recipient(&self, caller: &str, to: Option<String>) -> Result<String, Error> {
        let Some(to) = to else {
            return Ok(caller.to_owned());
        };
        match self {
            Self::Legacy(tx) if tx.seats().seen(&to)?.is_none() => Err(unknown_recipient(tx, &to)),
            Self::Group(_) if to == ADMIRAL => Err(refused(
                "reserved_seat",
                "`admiral` is not a seat in this versioned group; the operator is `general`",
            )),
            Self::Group(tx) if to != GENERAL && tx.seats().active_seen(&to)?.is_none() => {
                Err(unknown_group_recipient(tx, &to))
            }
            Self::Legacy(_) | Self::Group(_) => Ok(to),
        }
    }

    /// Refuse a watch for the operator unless `added_by` may mail the operator directly.
    ///
    /// A watch delivers mail as its reader, so the seat that set it carries the authority.
    pub(super) fn ensure_may_reach(&self, recipient: &str, added_by: &str) -> Result<(), Error> {
        match self {
            Self::Legacy(tx) if recipient == ADMIRAL => only_the_chief(tx, added_by),
            Self::Group(tx) if recipient == GENERAL => only_the_colonel(tx, added_by),
            Self::Legacy(_) | Self::Group(_) => Ok(()),
        }
    }

    /// Insert one watch message from `sender` and return its receipt.
    pub(super) fn deliver(
        &self,
        sender: &str,
        recipient: &str,
        sequence: &mut i64,
        body: &str,
        now: i64,
    ) -> Result<i64, Error> {
        let prefix = format!("watch-{now}");
        let id = match self {
            Self::Legacy(tx) => reserve_envelope_id(tx, sender, sequence, &prefix)?,
            Self::Group(tx) => reserve_group_envelope_id(tx, sender, sequence, &prefix)?,
        };
        each!(self, tx => tx.messages().insert(sender, recipient, &id, body, now))
    }

    pub(super) fn next_receipt(&self) -> Result<i64, Error> {
        each!(self, tx => tx.messages().next_receipt())
    }

    pub(super) fn mark_watch(&self, receipt: i64, name: &str, by: &str) -> Result<(), Error> {
        each!(self, tx => tx.messages().mark_watch(receipt, name, by))
    }

    pub(super) fn put(&self, watch: &NewWatch<'_>) -> Result<bool, Error> {
        each!(self, tx => tx.watch().put(watch))
    }

    pub(super) fn remove(&self, recipient: &str, name: &str) -> Result<Option<usize>, Error> {
        each!(self, tx => tx.watch().remove(recipient, name))
    }

    pub(super) fn set_state(
        &self,
        recipient: &str,
        name: &str,
        state: WatchState,
    ) -> Result<Option<bool>, Error> {
        each!(self, tx => tx.watch().set_state(recipient, name, state))
    }

    pub(super) fn record_read(
        &self,
        watch: &WatchEntry,
        now: i64,
        result: &str,
    ) -> Result<bool, Error> {
        each!(self, tx => tx.watch().record_read(watch, now, result))
    }

    pub(super) fn remembered(&self, seat: &str, probe: &str) -> Result<Vec<WatchHandover>, Error> {
        each!(self, tx => tx.watch().remembered(seat, probe))
    }

    pub(super) fn mark_handed(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
        now: i64,
    ) -> Result<bool, Error> {
        each!(self, tx => tx.watch().mark_handed(seat, probe, fingerprint, now))
    }

    pub(super) fn set_absent_reads(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
        reads: u32,
    ) -> Result<(), Error> {
        each!(self, tx => tx.watch().set_absent_reads(seat, probe, fingerprint, reads))
    }

    pub(super) fn forget_handed(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
    ) -> Result<bool, Error> {
        each!(self, tx => tx.watch().forget_handed(seat, probe, fingerprint))
    }

    pub(super) fn record_failure(
        &self,
        seat: &str,
        probe: &str,
        message: &str,
        now: i64,
    ) -> Result<bool, Error> {
        each!(self, tx => tx.watch().record_failure(seat, probe, message, now))
    }

    pub(super) fn clear_failure(&self, seat: &str, probe: &str) -> Result<(), Error> {
        each!(self, tx => tx.watch().clear_failure(seat, probe))
    }

    pub(super) fn register(
        &self,
        seat: &str,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<(i64, WatchRole), Error> {
        each!(self, tx => tx.watch_reader().register(seat, pid, now, expires_at))
    }

    pub(super) fn pulse(
        &self,
        id: i64,
        now: i64,
        renew_until: Option<i64>,
    ) -> Result<Option<WatchRole>, Error> {
        each!(self, tx => tx.watch_reader().pulse(id, now, renew_until))
    }

    pub(super) fn holds_lease(&self, id: i64, now: i64) -> Result<bool, Error> {
        each!(self, tx => tx.watch_reader().holds_lease(id, now))
    }

    pub(super) fn leave(&self, id: i64, now: i64) -> Result<(), Error> {
        each!(self, tx => tx.watch_reader().leave(id, now))
    }

    pub(super) fn stop(&self, now: i64) -> Result<(), Error> {
        each!(self, tx => tx.watch_reader().stop(now))
    }
}

/// Resolve the targeted room and its caller.
pub(super) fn resolve<'c>(ctx: &'c Ctx<'_>) -> Result<(Room<'c>, SeatRef<'c>), Error> {
    match ctx.target()? {
        Target::Legacy(mail) => Ok((
            Room::Legacy {
                store: &mail.store,
                name: &mail.room,
            },
            caller_ref(&mail.caller)?,
        )),
        Target::Home(group) => Ok((
            Room::Group {
                home: &group.home,
                id: &group.group,
            },
            caller_ref(&group.caller)?,
        )),
    }
}

fn named(name: &str, joined: bool) -> Result<Occupant, Error> {
    if !joined {
        return Err(not_joined());
    }
    Ok(Occupant {
        seat: name.to_owned(),
        generation: None,
    })
}

fn legacy_session(seat: Option<String>) -> Result<Occupant, Error> {
    seat.map(|seat| Occupant {
        seat,
        generation: None,
    })
    .ok_or_else(seat_required)
}

fn occupied(state: Option<GroupSeatState>) -> Result<Occupant, Error> {
    state
        .filter(|state| state.retired_at.is_none())
        .map(|state| Occupant {
            seat: state.name,
            generation: Some(state.generation),
        })
        .ok_or_else(|| {
            refused(
                "unknown_seat",
                "seat is not an active seat in this group; run `formation mail join` first",
            )
        })
}

fn holds(state: Option<GroupSeatState>, occupant: &Occupant) -> bool {
    state.is_some_and(|state| {
        state.retired_at.is_none() && Some(state.generation) == occupant.generation
    })
}

pub(super) fn superseded(seat: &str) -> Error {
    refused(
        "unauthorized_session",
        format!("seat {seat} was handed off or retired after this command started"),
    )
}

fn unbound() -> Error {
    refused(
        "unauthorized_session",
        "session is not bound to an active seat in this group",
    )
}

fn not_joined() -> Error {
    refused(
        "unknown_seat",
        "seat has not joined this room; run `formation mail join` first",
    )
}

fn seat_required() -> Error {
    refused(
        "seat_required",
        "seat required: pass --as <seat> or join this room from your session",
    )
}
