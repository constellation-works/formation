mod claim;

use cw_base::Kind;
use formation_store::contract::{
    GROUP_FORMAT_VERSION, GroupIdentityRequest, OpenGroup, OpeningAttempt,
};
use formation_store::{GroupId, HomeStore};
use std::path::Path;

use super::{Error, Outcome, SessionId, Store};
use claim::Claim;

/// The session-to-room pointer a join from a provider session records.
#[derive(Clone, Copy)]
pub(super) struct Route<'a> {
    pub(super) sessions_dir: &'a Path,
    pub(super) room: &'a str,
}

/// Legacy room join all-or-nothing.
///
/// The seat folder comes first, so a refused folder leaves the room untouched. A join from a
/// session then claims that session's route, and the binding and the pointer share one
/// transaction: a pointer that cannot be written rolls the binding back, and a binding that
/// cannot commit puts the previous pointer back.
pub(super) fn run(
    store: &Store,
    session: Option<&SessionId>,
    name: String,
    route: Option<Route<'_>>,
) -> Result<Outcome, Error> {
    let seat_dir = store.seat_dir(&name)?;
    let mut claimed = match session.zip(route) {
        Some((session, route)) => Some((Claim::take(route.sessions_dir, session)?, route.room)),
        None => None,
    };
    let bound = store.write(|tx| {
        let replaced = tx.seats().bind(&name, session)?;
        if let Some((claim, room)) = &mut claimed {
            claim.record(room)?;
        }
        Ok(replaced)
    });
    let replaced_session = match bound {
        Ok(replaced) => replaced,
        Err(error) => {
            return Err(match claimed {
                Some((claim, _)) => claim.abandon(error),
                None => error,
            });
        }
    };
    if let Some((claim, _)) = claimed {
        claim.keep();
    }
    Ok(Outcome::Joined {
        seat: name,
        replaced_session,
        seat_dir,
    })
}

/// V2 database-only join in `formation.sqlite3`.
///
/// Opens the group if absent and atomically binds the seat, occupant generation, indexed host
/// session route and seat history inside one SQLite write transaction. Creates no per-seat folder,
/// session pointer file or lock file.
pub(super) fn run_home(
    home: &HomeStore,
    group: &GroupId,
    session: Option<&SessionId>,
    name: String,
    actor: Option<&str>,
    now: i64,
) -> Result<Outcome, Error> {
    super::rule::unreserved_group(&name)?;
    let attempt = OpeningAttempt::try_new(format!("mail-join-{group}")).map_err(|_| {
        Error::new(
            Kind::Internal,
            "invalid_opening_attempt",
            std::io::Error::other("could not construct opening attempt for group join"),
        )
    })?;
    let bound = home.write(|tx| {
        if tx.groups().get(group)?.is_none() {
            let affected = [name.clone()];
            let _ = tx.groups().open(&OpenGroup {
                format_version: GROUP_FORMAT_VERSION,
                opening_attempt: &attempt,
                identity: GroupIdentityRequest::Local(Some(group)),
                title: None,
                actor,
                reason: "mail join",
                at: now,
                affected_ids: &affected,
                evidence_refs: &[],
            })?;
        }
        let scoped = tx.group(group)?;
        scoped.seats().bind_at(&name, session, now)
    })?;
    Ok(Outcome::JoinedGroup {
        group: group.as_str().to_owned(),
        seat: name,
        generation: bound.seat.generation,
        replaced_session: bound.replaced_session,
    })
}

#[cfg(test)]
mod tests;
