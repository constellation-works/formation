//! One watch interface over a legacy room and a current group.
//!
//! A legacy room is only read: its watches can be listed. A group seat has occupant generations: a
//! reader or a wait belongs to the occupant that started it and ends when that seat is handed off
//! or retired.

use formation_store::contract::{
    ADMIRAL, GENERAL, GroupLifecycle, GroupSeatState, NewWatch, Undelivered, WatchEntry,
    WatchHandover, WatchLeaseStatus, WatchRole, WatchState,
};
use formation_store::{GroupId, GroupSnapshot, GroupTx, HomeStore, Snapshot, Store};

use super::{Ctx, Error, SeatRef, caller_ref, refused};
use crate::app::mail::Reach;
use crate::app::mail::send::{only_the_colonel, unknown_recipient};
use crate::runtime::{Target, legacy_read_only, reserve_envelope_id, retired_seat_refusal};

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
            Self::Legacy { .. } => Err(legacy_read_only()),
            Self::Group { home, id } => home.write_group(id, |tx| apply(&RoomTx(tx))),
        }
    }

    /// Write as [`Self::write`] does, except that a closed group yields `None` and is not written.
    ///
    /// The lifecycle is read inside the write transaction, so a concurrent close cannot land
    /// between the check and the write. A legacy room refuses.
    pub(super) fn write_unless_closed_group<T>(
        &self,
        apply: impl FnOnce(&RoomTx<'_, '_>) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        match self {
            Self::Legacy { .. } => Err(legacy_read_only()),
            Self::Group { home, id } => home.write(|tx| {
                let closed = tx
                    .groups()
                    .get(id)?
                    .is_some_and(|record| matches!(record.lifecycle, GroupLifecycle::Closed(_)));
                if closed {
                    return Ok(None);
                }
                apply(&RoomTx(&tx.group(id)?)).map(Some)
            }),
        }
    }

    /// Refuse a legacy room, which is only read, and a closed group.
    pub(super) fn ensure_open(&self) -> Result<(), Error> {
        match self {
            Self::Legacy { .. } => Err(legacy_read_only()),
            Self::Group { id, .. } if self.read(|view| view.closed())? => {
                Err(refused("group_state", format!("group {id} is closed")))
            }
            Self::Group { .. } => Ok(()),
        }
    }
}

/// The seat behind a command and, in a group, the occupant generation that ran it.
pub(super) struct Occupant {
    pub(super) seat: String,
    generation: Option<u64>,
}

impl Occupant {
    /// The seat of a session whose binding the caller has already verified.
    pub(super) fn bound(seat: &str, generation: u64) -> Self {
        Self {
            seat: seat.to_owned(),
            generation: Some(generation),
        }
    }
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
            (Self::Group(group), SeatRef::Name(name)) => {
                occupied(group.group_id(), name, group.seats().get(name)?)
            }
            (Self::Group(group), SeatRef::Session(session)) => {
                let name = group.seats().by_session(session)?.ok_or_else(unbound)?;
                occupied(group.group_id(), &name, group.seats().get(&name)?)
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

    /// Whether `seat` receives or added an enabled watch that nobody reads. A legacy room has no
    /// reader.
    pub(super) fn lacks_reader(&self, seat: &str, now: i64) -> Result<bool, Error> {
        match self {
            Self::Legacy(_) => Ok(false),
            Self::Group(group) => group.watch().lacks_reader(seat, now),
        }
    }

    pub(super) fn watches(&self) -> Result<Vec<WatchEntry>, Error> {
        each!(self, view => view.watch().list())
    }
}

/// A write transaction on the group. A legacy room has none.
pub(super) struct RoomTx<'t, 'c>(&'t GroupTx<'c>);

impl RoomTx<'_, '_> {
    pub(super) fn occupant(&self, seat: SeatRef<'_>) -> Result<Occupant, Error> {
        match seat {
            SeatRef::Admiral => Err(seat_required()),
            SeatRef::Name(name) => occupied(self.0.group_id(), name, self.0.seats().get(name)?),
            SeatRef::Session(session) => {
                let name = self.0.seats().by_session(session)?.ok_or_else(unbound)?;
                occupied(self.0.group_id(), &name, self.0.seats().get(&name)?)
            }
        }
    }

    /// Refuse an occupant that has been handed off or retired since it started.
    pub(super) fn ensure_current(&self, occupant: &Occupant) -> Result<(), Error> {
        if holds(self.0.seats().get(&occupant.seat)?, occupant) {
            Ok(())
        } else {
            Err(superseded(&occupant.seat))
        }
    }

    /// The seat `to` names, or `caller` when it is absent.
    pub(super) fn recipient(&self, caller: &str, to: Option<String>) -> Result<String, Error> {
        let Some(to) = to else {
            return Ok(caller.to_owned());
        };
        if to == ADMIRAL {
            return Err(refused(
                "reserved_seat",
                "`admiral` is not a seat in this group; the operator is `general`",
            ));
        }
        if to != GENERAL && self.0.seats().active_seen(&to)?.is_none() {
            return Err(unknown_recipient(self.0, &to));
        }
        Ok(to)
    }

    /// Refuse a watch for the operator unless `added_by` may mail the operator directly.
    ///
    /// A watch delivers mail as its reader, so the seat that set it carries the authority.
    pub(super) fn ensure_may_reach(&self, recipient: &str, added_by: &str) -> Result<(), Error> {
        if recipient == GENERAL {
            only_the_colonel(self.0, added_by)?;
        }
        Ok(())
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
        let id = reserve_envelope_id(self.0, sender, sequence, &prefix)?;
        self.0.messages().insert(sender, recipient, &id, body, now)
    }

    pub(super) fn next_receipt(&self) -> Result<i64, Error> {
        self.0.messages().next_receipt()
    }

    pub(super) fn mark_watch(&self, receipt: i64, name: &str, by: &str) -> Result<(), Error> {
        self.0.messages().mark_watch(receipt, name, by)
    }

    /// Whether `seat` is joined and not retired.
    pub(super) fn active(&self, seat: &str) -> Result<bool, Error> {
        Ok(self.0.seats().active_seen(seat)?.is_some())
    }

    pub(super) fn watches(&self) -> Result<Vec<WatchEntry>, Error> {
        self.0.watch().list()
    }

    pub(super) fn reach(
        &self,
        seat: &str,
        now: i64,
    ) -> Result<Option<(GroupSeatState, Reach)>, Error> {
        crate::app::mail::reach::read(self.0, seat, now)
    }

    pub(super) fn undelivered_since(
        &self,
        before: i64,
        except: &str,
    ) -> Result<Vec<Undelivered>, Error> {
        self.0.messages().undelivered_since(before, except)
    }

    pub(super) fn has_watch_mail_after(
        &self,
        receipt: i64,
        watch: &str,
        id: &str,
    ) -> Result<bool, Error> {
        self.0.messages().has_watch_mail_after(receipt, watch, id)
    }

    /// Insert one envelope under a known identifier and return its receipt.
    pub(super) fn insert(
        &self,
        sender: &str,
        recipient: &str,
        id: &str,
        body: &str,
        now: i64,
    ) -> Result<i64, Error> {
        self.0.messages().insert(sender, recipient, id, body, now)
    }

    /// Whether `watch stop` ended the reading of this group's set.
    pub(super) fn reading_stopped(&self, now: i64) -> Result<bool, Error> {
        Ok(self.0.watch().readers(now)?.stopped_at.is_some())
    }

    pub(super) fn put(&self, watch: &NewWatch<'_>) -> Result<bool, Error> {
        self.0.watch().put(watch)
    }

    pub(super) fn remove(&self, recipient: &str, name: &str) -> Result<Option<usize>, Error> {
        self.0.watch().remove(recipient, name)
    }

    pub(super) fn set_state(
        &self,
        recipient: &str,
        name: &str,
        state: WatchState,
    ) -> Result<Option<bool>, Error> {
        self.0.watch().set_state(recipient, name, state)
    }

    pub(super) fn record_read(
        &self,
        watch: &WatchEntry,
        now: i64,
        result: &str,
    ) -> Result<bool, Error> {
        self.0.watch().record_read(watch, now, result)
    }

    pub(super) fn remembered(&self, seat: &str, probe: &str) -> Result<Vec<WatchHandover>, Error> {
        self.0.watch().remembered(seat, probe)
    }

    pub(super) fn mark_handed(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
        now: i64,
    ) -> Result<bool, Error> {
        self.0.watch().mark_handed(seat, probe, fingerprint, now)
    }

    pub(super) fn set_absent_reads(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
        reads: u32,
    ) -> Result<(), Error> {
        self.0
            .watch()
            .set_absent_reads(seat, probe, fingerprint, reads)
    }

    pub(super) fn forget_handed(
        &self,
        seat: &str,
        probe: &str,
        fingerprint: &str,
    ) -> Result<bool, Error> {
        self.0.watch().forget_handed(seat, probe, fingerprint)
    }

    pub(super) fn record_failure(
        &self,
        seat: &str,
        probe: &str,
        message: &str,
        now: i64,
    ) -> Result<bool, Error> {
        self.0.watch().record_failure(seat, probe, message, now)
    }

    pub(super) fn clear_failure(&self, seat: &str, probe: &str) -> Result<(), Error> {
        self.0.watch().clear_failure(seat, probe)
    }

    pub(super) fn register(
        &self,
        seat: &str,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<(i64, WatchRole), Error> {
        self.0.watch_reader().register(seat, pid, now, expires_at)
    }

    pub(super) fn register_vacant(
        &self,
        seat: &str,
        pid: u32,
        now: i64,
        expires_at: i64,
    ) -> Result<Option<i64>, Error> {
        self.0
            .watch_reader()
            .register_vacant(seat, pid, now, expires_at)
    }

    pub(super) fn pulse(
        &self,
        id: i64,
        now: i64,
        renew_until: Option<i64>,
    ) -> Result<Option<WatchRole>, Error> {
        self.0.watch_reader().pulse(id, now, renew_until)
    }

    pub(super) fn holds_lease(&self, id: i64, now: i64) -> Result<bool, Error> {
        self.0.watch_reader().holds_lease(id, now)
    }

    pub(super) fn leave(&self, id: i64, now: i64) -> Result<(), Error> {
        self.0.watch_reader().leave(id, now)
    }

    pub(super) fn stop(&self, now: i64) -> Result<(), Error> {
        self.0.watch_reader().stop(now)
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

fn occupied(group: &GroupId, name: &str, state: Option<GroupSeatState>) -> Result<Occupant, Error> {
    match state {
        Some(state) if state.retired_at.is_none() => Ok(Occupant {
            seat: state.name,
            generation: Some(state.generation),
        }),
        Some(_) => Err(refused("unknown_seat", retired_seat_refusal(name, group))),
        None => Err(refused(
            "unknown_seat",
            format!(
                "seat `{name}` is not an active seat in group `{group}`; \
                 run `formation mail join {name} --group {group}` from the seat's session first"
            ),
        )),
    }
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
    refused("unknown_seat", "seat never joined this group")
}

fn seat_required() -> Error {
    refused(
        "seat_required",
        "seat required: pass --as <seat> or join this group from your session",
    )
}
