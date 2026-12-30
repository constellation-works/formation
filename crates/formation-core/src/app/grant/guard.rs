//! Guards on a grant operation: the roster it needs, who is calling and what still authorizes.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{GENERAL, GrantRecord};
use formation_store::{GroupId, GroupSnapshot, GroupTx, RosterSeat, Snapshot};
use std::collections::{BTreeSet, HashSet};

use super::{ClassSpec, GrantEffect, rule};
use crate::app::roster::catalog::GroupVersion;
use crate::app::roster::keeper;
use crate::composition::Caller;
use crate::runtime::retired_seat_refusal;

/// Keep the full roster for attribution and parent chains. Only current seats count as staff.
pub(in crate::app) struct GrantRoster<'a> {
    pub(super) seats: &'a [RosterSeat],
    retired: HashSet<String>,
}

impl<'a> GrantRoster<'a> {
    pub(super) fn legacy(seats: &'a [RosterSeat]) -> Self {
        Self {
            seats,
            retired: HashSet::new(),
        }
    }

    pub(in crate::app) fn group(
        seats: &'a [RosterSeat],
        snapshot: &GroupSnapshot<'_>,
    ) -> Result<Self, Error> {
        let retired = snapshot
            .seats()
            .list()?
            .into_iter()
            .filter(|seat| seat.retired_at.is_some())
            .map(|seat| seat.name)
            .collect();
        Ok(Self { seats, retired })
    }

    pub(super) fn is_retired(&self, seat: &str) -> bool {
        self.retired.contains(seat)
    }

    pub(super) fn current_seats(&self) -> impl Iterator<Item = &'a RosterSeat> {
        self.seats
            .iter()
            .filter(|seat| !self.is_retired(&seat.name))
    }
}

/// One side of an authority change, including that side's house class definitions.
pub(super) struct Authority<'a> {
    grants: &'a [GrantRecord],
    classes: &'a [ClassSpec<'a>],
}

impl<'a> Authority<'a> {
    pub(super) fn new(grants: &'a [GrantRecord], classes: &'a [ClassSpec<'a>]) -> Self {
        Self { grants, classes }
    }

    /// Check the writer's actual decisions, including named workspaces hidden by an all line.
    /// Both snapshots belong to the transaction that will publish the change and its mail.
    pub(super) fn require_no_gain(
        &self,
        after: &Authority<'_>,
        version: GroupVersion,
        roster: &GrantRoster<'_>,
        writer: &str,
        caller: &Caller,
    ) -> Result<(), Error> {
        if matches!(caller, Caller::Admiral) {
            return Ok(());
        }
        let seat = find_roster_seat(roster.seats, writer)?;
        let mut workspaces = BTreeSet::from([rule::ALL_WORKSPACES]);
        for member in roster.seats {
            workspaces.extend(member.assigned_workspace_names());
        }
        let mut classes = BTreeSet::new();
        for state in [self, after] {
            classes.extend(state.classes.iter().map(|spec| spec.name));
            for grant in state.grants {
                classes.insert(grant.class.as_str());
                workspaces.insert(grant.workspace.as_str());
            }
        }
        for class in classes {
            for &workspace in &workspaces {
                let allowed = |state: &Authority<'_>| {
                    rule::evaluate_one_for(
                        version,
                        seat,
                        class,
                        workspace,
                        roster,
                        state.grants,
                        state.classes,
                    )
                    .filter(|entry| entry.effect == GrantEffect::Grant)
                };
                if let Some(winner) = allowed(after)
                    && allowed(self).as_ref() != Some(&winner)
                {
                    return Err(own_authority(class, workspace));
                }
            }
        }
        Ok(())
    }
}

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

pub(super) fn retired_target(seat: &str, group: &GroupId) -> Error {
    rule::refused(
        "seat_retired",
        format!("seat `{seat}` is retired in group `{group}`"),
    )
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
            let rostered = roster.iter().any(|seat| seat.name == *name);
            if tx.seats().active_seen(name)?.is_some() {
                Ok(name.clone())
            } else if tx
                .seats()
                .get(name)?
                .is_some_and(|state| state.retired_at.is_some())
            {
                let code = if rostered {
                    "seat_required"
                } else {
                    "unknown_seat"
                };
                Err(rule::refused(
                    code,
                    retired_seat_refusal(name, tx.group_id()),
                ))
            } else if rostered {
                Err(rule::refused(
                    "seat_required",
                    format!(
                        "seat `{name}` is not an active seat in group `{group}`; \
                         run `formation mail join {name} --group {group}` \
                         from the seat's session first",
                        group = tx.group_id(),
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

pub(super) fn own_authority(class: &str, workspace: &str) -> Error {
    let mut message =
        format!("only the general may grant you `{class}` in `{workspace}` from a terminal");
    if message.len() >= 200 {
        // Each identifier is at most 96 ASCII bytes.
        message = format!("{class} @ {workspace}");
    }
    rule::refused("own_authority", message)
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
