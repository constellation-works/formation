use formation_store::GroupTx;
use formation_store::contract::{GroupIdOrigin, SeatStartState};
use serde::{Deserialize, Serialize};

use super::{Error, Outcome, SessionId};
use crate::Env;
use crate::app::roster::start_holds_seat;
use crate::composition::HomeJoinContext;

/// Host operations for an explicitly linked Scribe group.
pub trait Scribe {
    /// Read the group's identity before requesting membership. Scribe also accepts prefixes.
    fn show(&self, group: &str) -> Option<Vec<u8>>;

    /// Attempt one join, without opening a group or forcing a replacement.
    fn join(&self, request: ScribeJoin<'_>) -> bool;
}

/// One membership request for the session bound by Formation.
pub struct ScribeJoin<'a> {
    /// Stable Scribe group id.
    pub group: &'a str,
    /// Formation seat.
    pub seat: &'a str,
    /// Model from the roster, or the provider for a seat without a model.
    pub author: String,
    /// Rank from the applied roster.
    pub role: Option<String>,
    /// Scribe provider for the selected host.
    pub provider: &'static str,
    /// Only the selected provider's session variable and value.
    pub session: (&'static str, &'a str),
}

/// The optional link never changes the result of a committed Formation join.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScribeStatus {
    /// The operator opened a local group.
    NotLinked,
    /// A headless seat has no chat to add.
    NoSession,
    /// No membership change was requested.
    Unchanged,
    /// Scribe accepted the membership.
    Joined,
    /// The group could not be read.
    Unavailable,
    /// Scribe refused, returned an unexpected group or did not confirm the write.
    Unconfirmed,
}

enum Membership<'a> {
    Skip(ScribeStatus),
    Join(&'a dyn Scribe, ScribeJoin<'a>),
}

/// Bind and snapshot the link together. A child must never run inside the write transaction.
pub(super) fn run(
    ctx: &HomeJoinContext,
    env: &Env,
    name: String,
    scribe: Option<&dyn Scribe>,
    now: i64,
) -> Result<Outcome, Error> {
    super::rule::unreserved_group(&name)?;
    let session = ctx.session.as_ref();
    let (bound, link) = ctx.home.write(|tx| {
        let scoped = tx.group(&ctx.group)?;
        guard_host_start(&scoped, &name, session)?;
        let link = membership(&scoped, ctx, env, &name, scribe)?;
        let bound = scoped.seats().bind_at(&name, session, now)?;
        Ok((bound, link))
    })?;
    let group = ctx.group.as_str();
    let status = match link {
        Membership::Join(port, request) => link_session(port, request),
        Membership::Skip(status) => status,
    };
    Ok(Outcome::Joined {
        group: group.to_owned(),
        seat: name,
        generation: bound.seat.generation,
        replaced_session: bound.replaced_session,
        scribe: status,
    })
}

fn membership<'a>(
    tx: &GroupTx<'_>,
    ctx: &'a HomeJoinContext,
    env: &Env,
    name: &'a str,
    scribe: Option<&'a dyn Scribe>,
) -> Result<Membership<'a>, Error> {
    if tx.record().id_origin != GroupIdOrigin::Scribe {
        return Ok(Membership::Skip(ScribeStatus::NotLinked));
    }
    let (Some(session), Some((key, provider, _))) = (&ctx.session, env.session_source()) else {
        return Ok(Membership::Skip(ScribeStatus::NoSession));
    };
    let Some(port) = scribe else {
        return Ok(Membership::Skip(ScribeStatus::Unchanged));
    };
    // A host can bind its session before the seat runs its first mail join.
    if tx
        .seats()
        .get(name)?
        .is_some_and(|seat| seat.session_id.as_ref() == Some(session))
        && tx
            .seat_start(name)?
            .is_none_or(|start| start.state == SeatStartState::Planned)
    {
        return Ok(Membership::Skip(ScribeStatus::Unchanged));
    }
    let seat = tx
        .roster()
        .seats()?
        .into_iter()
        .find(|seat| seat.name == name);
    let (author, role) = match seat {
        Some(seat) => (seat.model, Some(seat.role)),
        None => (None, None),
    };
    Ok(Membership::Join(
        port,
        ScribeJoin {
            group: ctx.group.as_str(),
            seat: name,
            author: author.unwrap_or_else(|| provider.to_owned()),
            role,
            provider,
            session: (key, session.as_str()),
        },
    ))
}

fn link_session(port: &dyn Scribe, request: ScribeJoin<'_>) -> ScribeStatus {
    #[derive(Deserialize)]
    struct Group {
        id: String,
        closed: serde_json::Value,
        seats: Vec<Seat>,
    }
    #[derive(Deserialize)]
    struct Seat {
        name: String,
        transcripts: Vec<String>,
    }
    let Some(bytes) = port.show(request.group) else {
        return ScribeStatus::Unavailable;
    };
    let Ok(found) = serde_json::from_slice::<Group>(&bytes) else {
        return ScribeStatus::Unconfirmed;
    };
    if found.id != request.group || !found.closed.is_null() {
        return ScribeStatus::Unconfirmed;
    }
    if found.seats.iter().any(|seat| {
        seat.name == request.seat && seat.transcripts.iter().any(|id| id == request.session.1)
    }) {
        return ScribeStatus::Unchanged;
    }
    if port.join(request) {
        ScribeStatus::Joined
    } else {
        ScribeStatus::Unconfirmed
    }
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
