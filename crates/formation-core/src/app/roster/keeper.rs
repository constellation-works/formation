//! Room/group authority: the operator, or the opening chief (v1) / colonel (v2), keeps the group.
//!
//! Roster replacement, house loads, grant revocation, closing and carry-over each change the
//! whole room or group, so each calls [`require`] with the caller it resolved. The check reads
//! the current roster, the seat recorded as having applied it and the joined seats, from a write
//! transaction or a read snapshot.

use cw_base::{Error, Kind};
use formation_store::contract::SeatHistoryEvent;
use formation_store::contract::roster::Rank;
use formation_store::{GroupSnapshot, GroupTx, Role, RosterSeat, SessionId, Snapshot, Tx};

use crate::app::roster::catalog::GroupVersion;
use crate::composition::Caller;

/// The identity a room-administration command acts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claimant<'a> {
    /// The operator (`admiral` in legacy rooms, `general` in versioned groups).
    Admiral,
    /// A named seat; it must be joined (and active) in the room or group being judged.
    Seat(&'a str),
    /// A caller with no seat in the room or group.
    Unbound,
}

impl<'a> Claimant<'a> {
    /// The claimant for a composed caller and the seat it resolved to in the room being judged.
    pub(crate) fn of(caller: &Caller, seat: Option<&'a str>) -> Self {
        match (caller, seat) {
            (Caller::Admiral, _) => Self::Admiral,
            (_, Some(name)) => Self::Seat(name),
            (_, None) => Self::Unbound,
        }
    }
}

/// Whether a refusal may name the room's opening chief or colonel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disclose {
    /// The caller is acting in this room/group; name its opening chief or colonel.
    Holder,
    /// The room/group is another source the caller reads from; name nothing from it.
    Nothing,
}

/// The one-line refusal message.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refusal(String);

/// The records the rule reads, from a write transaction or a read snapshot.
pub(crate) trait RoomRecords {
    /// Group format rule generation for this room or group.
    fn group_version(&self) -> Result<GroupVersion, Error>;

    /// The room's current roster.
    fn roster_seats(&self) -> Result<Vec<RosterSeat>, Error>;

    /// The seat recorded as having applied the current roster, if any.
    fn applied_by(&self) -> Result<Option<String>, Error>;

    /// Whether `seat` is currently joined (and active) in the room or group.
    fn joined(&self, seat: &str) -> Result<bool, Error>;
}

impl RoomRecords for Tx<'_> {
    fn group_version(&self) -> Result<GroupVersion, Error> {
        Ok(GroupVersion::from_record(self.group().get()?.as_ref()))
    }

    fn roster_seats(&self) -> Result<Vec<RosterSeat>, Error> {
        self.roster().seats()
    }

    fn applied_by(&self) -> Result<Option<String>, Error> {
        Ok(self.roster().application()?.and_then(|(_, by)| by))
    }

    fn joined(&self, seat: &str) -> Result<bool, Error> {
        Ok(self.seats().seen(seat)?.is_some())
    }
}

impl RoomRecords for Snapshot {
    fn group_version(&self) -> Result<GroupVersion, Error> {
        Ok(GroupVersion::from_store_format(
            &self.group().store_format()?,
        ))
    }

    fn roster_seats(&self) -> Result<Vec<RosterSeat>, Error> {
        self.roster().seats()
    }

    fn applied_by(&self) -> Result<Option<String>, Error> {
        Ok(self.roster().application()?.and_then(|(_, by)| by))
    }

    fn joined(&self, seat: &str) -> Result<bool, Error> {
        self.seats().contains(seat)
    }
}

impl RoomRecords for GroupTx<'_> {
    fn group_version(&self) -> Result<GroupVersion, Error> {
        Ok(GroupVersion::from_format(self.record().format_version))
    }

    fn roster_seats(&self) -> Result<Vec<RosterSeat>, Error> {
        self.roster().seats()
    }

    fn applied_by(&self) -> Result<Option<String>, Error> {
        Ok(self.roster().application()?.and_then(|(_, by)| by))
    }

    fn joined(&self, seat: &str) -> Result<bool, Error> {
        Ok(self.seats().active_seen(seat)?.is_some())
    }
}

impl RoomRecords for GroupSnapshot<'_> {
    fn group_version(&self) -> Result<GroupVersion, Error> {
        Ok(GroupVersion::from_format(self.record().format_version))
    }

    fn roster_seats(&self) -> Result<Vec<RosterSeat>, Error> {
        self.roster().seats()
    }

    fn applied_by(&self) -> Result<Option<String>, Error> {
        Ok(self.roster().application()?.and_then(|(_, by)| by))
    }

    fn joined(&self, seat: &str) -> Result<bool, Error> {
        self.seats().contains_active(seat)
    }
}

/// The room's opening chief under its current legacy roster.
///
/// The recorded applier counts while it is still a chief on the roster. Otherwise the roster's
/// sole chief is the opening chief; with several chiefs and no such record there is none.
pub(crate) fn opening_chief<'a>(
    roster: &'a [RosterSeat],
    applied_by: Option<&str>,
) -> Option<&'a str> {
    opening_rank(roster, applied_by, Role::Chief.as_str())
}

/// The group's opening colonel under its current platoon-command roster.
pub(crate) fn opening_colonel<'a>(
    roster: &'a [RosterSeat],
    applied_by: Option<&str>,
) -> Option<&'a str> {
    opening_rank(roster, applied_by, Rank::Colonel.as_str())
}

fn opening_rank<'a>(
    roster: &'a [RosterSeat],
    applied_by: Option<&str>,
    rank: &str,
) -> Option<&'a str> {
    let mut leaders = roster.iter().filter(|seat| seat.role == rank);
    if let Some(recorded) = applied_by
        && let Some(seat) = leaders.clone().find(|seat| seat.name == recorded)
    {
        return Some(seat.name.as_str());
    }
    let sole = leaders.next()?;
    leaders.next().is_none().then_some(sole.name.as_str())
}

/// Refuse `action` unless `claimant` holds room/group authority in `room`.
///
/// # Errors
/// Refuses with `opening_chief_required` (v1) or `opening_colonel_required` (v2) when the
/// claimant is neither the operator nor the joined opening commander; store errors pass through.
pub(crate) fn require(
    room: &impl RoomRecords,
    claimant: Claimant<'_>,
    action: &str,
    disclose: Disclose,
) -> Result<(), Error> {
    let name = match claimant {
        Claimant::Admiral => return Ok(()),
        Claimant::Seat(name) => Some(name),
        Claimant::Unbound => None,
    };
    let version = room.group_version()?;
    let roster = room.roster_seats()?;
    let applied_by = room.applied_by()?;
    let leader = match version {
        GroupVersion::Legacy => opening_chief(&roster, applied_by.as_deref()),
        GroupVersion::Platoon => opening_colonel(&roster, applied_by.as_deref()),
    };
    if let (Some(name), Some(leader)) = (name, leader)
        && name == leader
        && room.joined(name)?
    {
        return Ok(());
    }
    let (code, rank_label, op_label, noun) = match version {
        GroupVersion::Legacy => ("opening_chief_required", "chief", "admiral", "room"),
        GroupVersion::Platoon => ("opening_colonel_required", "colonel", "general", "group"),
    };
    let message = match (disclose, leader) {
        (Disclose::Nothing, _) => format!(
            "only that {noun}'s opening {rank_label} or the {op_label} may run `{action}` from it"
        ),
        (Disclose::Holder, Some(leader)) => format!(
            "only the opening {rank_label} `{leader}`, joined to this {noun}, or the {op_label} may run `{action}`"
        ),
        (Disclose::Holder, None) => format!(
            "only the {op_label} may run `{action}`: this {noun} has no single opening {rank_label} on record"
        ),
    };
    Err(Error::new(Kind::Refused, code, Refusal(message)))
}

/// Verify source-group authority when carrying out of a closed versioned group (whose live
/// session routes were released on close).
pub(crate) fn require_closed_group_source(
    source: &GroupSnapshot<'_>,
    caller: &Caller,
    session: Option<&SessionId>,
    action: &str,
) -> Result<(), Error> {
    if matches!(caller, Caller::Admiral) {
        return Ok(());
    }
    let roster = source.roster().seats()?;
    let applied_by = source.roster().application()?.and_then(|(_, by)| by);
    let Some(colonel) = opening_colonel(&roster, applied_by.as_deref()) else {
        return Err(Error::new(
            Kind::Refused,
            "opening_colonel_required",
            Refusal(format!(
                "only that group's opening colonel or the general may run `{action}` from it"
            )),
        ));
    };
    let authorized = if let Some(session_id) = session {
        source
            .seats()
            .history(colonel)?
            .last()
            .is_some_and(|entry| {
                entry.event == SeatHistoryEvent::GroupClose
                    && entry.replaced_session_id.as_ref() == Some(session_id)
            })
    } else if let Caller::Explicit(name) = caller {
        name == colonel && source.seats().contains(colonel)?
    } else {
        false
    };
    if authorized {
        return Ok(());
    }
    Err(Error::new(
        Kind::Refused,
        "opening_colonel_required",
        Refusal(format!(
            "only that group's opening colonel or the general may run `{action}` from it"
        )),
    ))
}
