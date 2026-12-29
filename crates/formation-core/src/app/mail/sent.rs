use formation_store::contract::GENERAL;
use formation_store::{GroupId, HomeStore, Snapshot};

use super::{Error, Outcome, SeatRef, read_seat, refused};
use crate::runtime;

pub(super) fn run(snapshot: &Snapshot, caller: SeatRef<'_>, limit: i64) -> Result<Outcome, Error> {
    if limit < 1 {
        return Err(refused(
            "invalid_limit",
            "--limit must be a positive integer",
        ));
    }
    let seat = read_seat(snapshot, caller)?;
    let (total, messages) = snapshot.messages().sent(&seat, limit)?;
    Ok(Outcome::SentHistory { messages, total })
}

pub(super) fn run_group(
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    limit: i64,
) -> Result<Outcome, Error> {
    if limit < 1 {
        return Err(refused(
            "invalid_limit",
            "--limit must be a positive integer",
        ));
    }
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let seat = match caller {
        SeatRef::Admiral => GENERAL.to_owned(),
        SeatRef::Name(name) => {
            if snapshot
                .seats()
                .get(name)?
                .is_some_and(|state| state.retired_at.is_some())
            {
                return Err(refused(
                    "unknown_seat",
                    runtime::retired_seat_refusal(name, group),
                ));
            }
            if !snapshot.seats().contains_active(name)? {
                return Err(refused(
                    "unknown_seat",
                    format!(
                        "seat `{name}` is not an active seat in group `{group}`; \
                         run `formation mail join {name} --group {group}` \
                         from the seat's session first"
                    ),
                ));
            }
            name.to_owned()
        }
        SeatRef::Session(session) => snapshot.seats().by_session(session)?.ok_or_else(|| {
            refused(
                "unauthorized_session",
                "session is not bound to an active seat in this group",
            )
        })?,
    };
    let (total, messages) = snapshot.messages().sent(&seat, limit)?;
    Ok(Outcome::SentHistory { messages, total })
}
