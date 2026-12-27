//! Guards on a grant operation: the roster it needs, who is calling and what still authorizes.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{GENERAL, GrantRecord};
use formation_store::{GroupSnapshot, GroupTx, RosterSeat, Snapshot};

use super::{GrantEffect, rule};
use crate::app::roster::keeper;
use crate::composition::Caller;

/// The grants that still authorize: a day grant ends with its room, so a closed room keeps only
/// its withholds, which only narrow authority.
pub(in crate::app) fn authorizing(grants: Vec<GrantRecord>, closed: bool) -> Vec<GrantRecord> {
    if !closed {
        return grants;
    }
    grants
        .into_iter()
        .filter(|grant| grant.effect != GrantEffect::Grant)
        .collect()
}

pub(in crate::app) fn require_roster_snapshot(
    snapshot: &Snapshot,
) -> Result<Vec<RosterSeat>, Error> {
    let seats = snapshot.roster().seats()?;
    if seats.is_empty() {
        return Err(no_roster());
    }
    Ok(seats)
}

/// The roster a list reads against. A legacy room that never had one lists nothing from it.
pub(in crate::app) fn listed_roster_snapshot(
    snapshot: &Snapshot,
) -> Result<Vec<RosterSeat>, Error> {
    snapshot.roster().seats()
}

pub(in crate::app) fn require_roster_group_tx(tx: &GroupTx<'_>) -> Result<Vec<RosterSeat>, Error> {
    let seats = tx.roster().seats()?;
    if seats.is_empty() {
        return Err(no_group_roster());
    }
    Ok(seats)
}

pub(in crate::app) fn require_roster_group_snapshot(
    snapshot: &GroupSnapshot<'_>,
) -> Result<Vec<RosterSeat>, Error> {
    let seats = snapshot.roster().seats()?;
    if seats.is_empty() {
        return Err(no_group_roster());
    }
    Ok(seats)
}

fn no_roster() -> Error {
    rule::refused("no_roster", "this group never had a roster")
}

fn no_group_roster() -> Error {
    rule::refused(
        "no_roster",
        "no roster applied to this group; apply a group plan first",
    )
}

pub(in crate::app) fn find_roster_seat<'a>(
    roster: &'a [RosterSeat],
    name: &str,
) -> Result<&'a RosterSeat, Error> {
    roster.iter().find(|seat| seat.name == name).ok_or_else(|| {
        rule::refused(
            "unknown_seat",
            format!("seat `{name}` is not in the applied roster"),
        )
    })
}

/// Resolve the active joined seat or terminal general entering a group grant change.
pub(super) fn require_joined_caller_group_tx(
    tx: &GroupTx<'_>,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<String, Error> {
    match caller {
        Caller::Admiral => Ok(GENERAL.to_owned()),
        Caller::Explicit(name) => {
            if name == Rank::Private.as_str()
                || roster
                    .iter()
                    .find(|seat| seat.name == *name)
                    .is_some_and(|seat| seat.role == Rank::Private.as_str())
            {
                return Err(rule::private_no_seat());
            }
            if tx.seats().active_seen(name)?.is_some() {
                Ok(name.clone())
            } else if roster.iter().any(|seat| seat.name == *name) {
                Err(rule::refused(
                    "seat_required",
                    format!(
                        "seat `{name}` is not an active seat in this group; run `formation mail join` first"
                    ),
                ))
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this group"),
                ))
            }
        }
        Caller::Session(session) => {
            let Some(bound) = tx.seats().by_session(session)? else {
                return Err(rule::refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ));
            };
            if roster
                .iter()
                .find(|seat| seat.name == bound)
                .is_some_and(|seat| seat.role == Rank::Private.as_str())
            {
                return Err(rule::private_no_seat());
            }
            Ok(bound)
        }
        Caller::None => Err(seat_required()),
    }
}

/// Refuse a group-wide change unless the resolved caller holds group authority.
pub(in crate::app) fn require_group_authority_tx(
    tx: &GroupTx<'_>,
    caller: &Caller,
    seat: &str,
    action: &str,
) -> Result<(), Error> {
    let claimant = keeper::Claimant::of(caller, Some(seat));
    keeper::require(tx, claimant, action, keeper::Disclose::Holder)
}

fn seat_required() -> Error {
    rule::refused(
        "seat_required",
        "pass --as <seat> or join this group from your session before changing a grant",
    )
}

pub(super) fn validate_caller_snapshot(
    snapshot: &Snapshot,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<(), Error> {
    match caller {
        Caller::Explicit(name) => {
            if roster.iter().any(|seat| seat.name == *name) || snapshot.seats().contains(name)? {
                Ok(())
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this group"),
                ))
            }
        }
        Caller::Session(_) | Caller::None | Caller::Admiral => Ok(()),
    }
}

pub(super) fn validate_caller_group_snapshot(
    snapshot: &GroupSnapshot<'_>,
    caller: &Caller,
    roster: &[RosterSeat],
) -> Result<(), Error> {
    match caller {
        Caller::Explicit(name) => {
            if name == Rank::Private.as_str() {
                return Err(rule::private_no_seat());
            }
            if roster.iter().any(|seat| seat.name == *name) || snapshot.seats().contains(name)? {
                Ok(())
            } else {
                Err(rule::refused(
                    "unknown_seat",
                    format!("seat `{name}` is not in the applied roster or joined to this group"),
                ))
            }
        }
        Caller::Session(session) => {
            if snapshot.seats().by_session(session)?.is_some() {
                Ok(())
            } else {
                Err(rule::refused(
                    "unauthorized_session",
                    "session is not bound to an active seat in this group",
                ))
            }
        }
        Caller::None | Caller::Admiral => Ok(()),
    }
}
