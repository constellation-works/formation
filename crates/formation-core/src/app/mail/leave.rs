use formation_store::{GroupId, HomeStore};

use super::{Error, Outcome, SeatRef, refused};
use crate::app::roster;

/// Release the seat the calling session holds, so the session can join another group.
///
/// Only a seat outside the applied roster is released this way: nobody else can retire it. A seat
/// on the roster has a place in the group that its colonel hands over or retires.
pub(super) fn run(
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    now: i64,
) -> Result<Outcome, Error> {
    let SeatRef::Session(session) = caller else {
        return Err(refused(
            "unauthorized_session",
            "a seat is left only from the session that holds it, without --as",
        ));
    };
    home.write_group(group, |tx| {
        let seats = tx.seats();
        let held = match seats.by_session(session)? {
            Some(name) => seats.get(&name)?,
            None => None,
        };
        let Some(seat) = held.filter(|seat| seat.session_id.as_ref() == Some(session)) else {
            return Err(refused(
                "unauthorized_session",
                "session is not bound to an active seat in this group",
            ));
        };
        let name = seat.name;
        if tx.roster().seats()?.iter().any(|entry| entry.name == name) {
            return Err(refused(
                "seat_on_roster",
                format!(
                    "seat {name} is on the roster of group {group}; its colonel hands it over with \
                     `formation group start` or retires it with `formation roster retire`"
                ),
            ));
        }
        let obligations = roster::seat_obligations(tx, &name, now)?;
        if !obligations.is_empty() {
            return Err(refused(
                "seat_obligations",
                format!(
                    "cannot leave seat {name} in group {group} while obligations remain: {}",
                    obligations.join("; ")
                ),
            ));
        }
        seats.leave(&name, seat.generation, now)?;
        Ok(Outcome::Left {
            group: group.as_str().to_owned(),
            seat: name,
        })
    })
}
