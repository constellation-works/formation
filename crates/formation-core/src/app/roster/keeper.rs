//! Room authority: the admiral, or the room's opening chief, keeps the room.
//!
//! Roster replacement, house loads, grant revocation, closing and carry-over each change the
//! whole room, so each calls [`require`] with the caller it resolved. The check reads the
//! current roster, the seat recorded as having applied it and the joined seats, from a write
//! transaction or a read snapshot.

use cw_base::{Error, Kind};
use formation_store::{Role, RosterSeat, Snapshot, Tx};

use crate::composition::Caller;

/// The identity a room-administration command acts as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Claimant<'a> {
    /// The operator, as composition defines a terminal call.
    Admiral,
    /// A named seat; it must be joined to the room being judged.
    Seat(&'a str),
    /// A caller with no seat in the room.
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

/// Whether a refusal may name the room's opening chief.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disclose {
    /// The caller is acting in this room; name its opening chief.
    Holder,
    /// The room is another room the caller reads from; name nothing from it.
    Nothing,
}

/// The one-line refusal message.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refusal(String);

/// The records the rule reads, from a write transaction or a read snapshot.
pub(crate) trait RoomRecords {
    /// The room's current roster.
    fn roster_seats(&self) -> Result<Vec<RosterSeat>, Error>;

    /// The seat recorded as having applied the current roster, if any.
    fn applied_by(&self) -> Result<Option<String>, Error>;

    /// Whether `seat` has joined the room.
    fn joined(&self, seat: &str) -> Result<bool, Error>;
}

impl RoomRecords for Tx<'_> {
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

/// The room's opening chief under its current roster.
///
/// The recorded applier counts while it is still a chief on the roster. Otherwise the roster's
/// sole chief is the opening chief; with several chiefs and no such record there is none.
pub(crate) fn opening_chief<'a>(
    roster: &'a [RosterSeat],
    applied_by: Option<&str>,
) -> Option<&'a str> {
    let mut chiefs = roster
        .iter()
        .filter(|seat| seat.role == Role::Chief.as_str());
    if let Some(recorded) = applied_by
        && let Some(seat) = chiefs.clone().find(|seat| seat.name == recorded)
    {
        return Some(seat.name.as_str());
    }
    let sole = chiefs.next()?;
    chiefs.next().is_none().then_some(sole.name.as_str())
}

/// Refuse `action` unless `claimant` holds room authority in `room`.
///
/// # Errors
/// Refuses with `opening_chief_required` when the claimant is neither the admiral nor the
/// room's opening chief joined to it; store errors pass through.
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
    let roster = room.roster_seats()?;
    let applied_by = room.applied_by()?;
    let chief = opening_chief(&roster, applied_by.as_deref());
    if let (Some(name), Some(chief)) = (name, chief)
        && name == chief
        && room.joined(name)?
    {
        return Ok(());
    }
    let message = match (disclose, chief) {
        (Disclose::Nothing, _) => {
            format!("only that room's opening chief or the admiral may run `{action}` from it")
        }
        (Disclose::Holder, Some(chief)) => format!(
            "only the opening chief `{chief}`, joined to this room, or the admiral may run `{action}`"
        ),
        (Disclose::Holder, None) => format!(
            "only the admiral may run `{action}`: this room has no single opening chief on record"
        ),
    };
    Err(Error::new(
        Kind::Refused,
        "opening_chief_required",
        Refusal(message),
    ))
}
