use formation_store::contract::SeatStartState;
use formation_store::{GroupId, GroupTx, HomeStore};

use super::{Error, Outcome, SessionId};
use crate::app::roster::start_holds_seat;

/// Join a seat in `formation.sqlite3`.
///
/// Atomically binds the seat, occupant generation, indexed host session route and seat history
/// inside one SQLite write transaction. An absent group is refused: only `group add` opens one,
/// with its plan and pinned duties. Creates no per-seat folder, session pointer file or lock file.
pub(super) fn run(
    home: &HomeStore,
    group: &GroupId,
    session: Option<&SessionId>,
    name: String,
    now: i64,
) -> Result<Outcome, Error> {
    super::rule::unreserved_group(&name)?;
    let bound = home.write(|tx| {
        let scoped = tx.group(group)?;
        guard_host_start(&scoped, &name, session)?;
        scoped.seats().bind_at(&name, session, now)
    })?;
    Ok(Outcome::Joined {
        group: group.as_str().to_owned(),
        seat: name,
        generation: bound.seat.generation,
        replaced_session: bound.replaced_session,
    })
}

/// A host-managed seat takes no join from another session.
///
/// While a host start is pending, Formation binds only the session the host verifies, so a join
/// cannot claim the seat first. An online seat, or one whose host replacement failed while its
/// verified session remains bound, changes occupant only through an authenticated replacement, so
/// a stale or unverified session cannot take it back by joining.
fn guard_host_start(
    tx: &GroupTx<'_>,
    name: &str,
    session: Option<&SessionId>,
) -> Result<(), Error> {
    let Some(start) = tx.seat_start(name)? else {
        return Ok(());
    };
    let group = tx.group_id();
    match start.state {
        SeatStartState::Planned => Ok(()),
        SeatStartState::Starting => Err(super::refused(
            "start_pending",
            format!(
                "a host start is pending for seat {name}; Formation binds the session the host \
                 verifies. Reconcile it with `formation group start {group} \
                 --seat {name}`"
            ),
        )),
        SeatStartState::Online | SeatStartState::Failed => {
            let current = tx.seats().get(name)?;
            if start.state == SeatStartState::Failed && !start_holds_seat(&start, current.as_ref())
            {
                return Ok(());
            }
            let holder = current.as_ref().and_then(|seat| seat.session_id.as_ref());
            if session.is_some() && holder == session {
                return Ok(());
            }
            let generation = current.map_or(0, |seat| seat.generation);
            let status = if start.state == SeatStartState::Online {
                "is online with"
            } else {
                "is still occupied by"
            };
            Err(super::refused(
                "seat_occupied",
                format!(
                    "seat {name} {status} a verified session; hand it off with \
                     `formation group start {group} --seat {name} --replace \
                     --generation {generation}`"
                ),
            ))
        }
    }
}
