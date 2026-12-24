//! Cross-group carry of open requests from a previous room or group.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{ADMIRAL, GENERAL, GroupLifecycle, Request, RequestState};
use formation_store::{RosterSeat, SessionId};

use super::operator;
use super::rule::{self, Failure};
use crate::app::grant;
use crate::app::mail;
use crate::app::roster::catalog::GroupVersion;
use crate::app::roster::{self, keeper};
use crate::composition::{self, Caller, HomeGroupContext};
use crate::runtime::{Ctx, Target};

/// The command name room/group-authority refusals give for carry-over.
const CARRY: &str = "request carry";

pub(super) fn run(ctx: &Ctx<'_>, from: &str) -> Result<Vec<Request>, Error> {
    if from.trim().is_empty() {
        return Err(Failure::CarryEndpointsRequired.into());
    }
    match ctx.target()? {
        Target::Legacy(_) => Err(mail::read_only()),
        Target::Home(home_group) => carry_group(ctx, home_group, from),
    }
}

fn carry_group(
    ctx: &Ctx<'_>,
    home_group: &HomeGroupContext,
    from: &str,
) -> Result<Vec<Request>, Error> {
    // Cross-group carry always requires explicit named source and destination endpoints.
    if !home_group.explicit_target {
        return Err(Failure::CarryEndpointsRequired.into());
    }
    if from == home_group.group.as_str() {
        return Err(Failure::CarrySameEndpoint(from.to_owned()).into());
    }

    let session = composition::known_session(ctx.env)?;
    // Judge destination before inspecting source, so a refusal discloses nothing from source.
    let dest_home_snap = home_group.home.read()?;
    let dest_snap = dest_home_snap.group(&home_group.group)?;
    if matches!(dest_snap.record().lifecycle, GroupLifecycle::Closed(_)) {
        return Err(Error::new(
            cw_base::Kind::Refused,
            "group_state",
            std::io::Error::other("group is closed"),
        ));
    }
    grant::require_roster_group_snapshot(&dest_snap)?;
    let dest_seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
        dest_snap.seats().by_session(id)
    })?;
    if session.is_some() && dest_seat.is_none() {
        return Err(Failure::UnauthorizedSession(
            "session is not bound to an active seat in this group".to_owned(),
        )
        .into());
    }
    let dest_claimant = keeper::Claimant::of(&home_group.caller, dest_seat.as_deref());
    keeper::require(&dest_snap, dest_claimant, CARRY, keeper::Disclose::Holder)?;
    drop(dest_home_snap);

    let open = if let Some((source_home, source_group_id)) =
        composition::compose_named_home_group(ctx.env, from)?
    {
        let source_home_snap = source_home.read()?;
        let source_snap = source_home_snap.group(&source_group_id)?;
        if matches!(source_snap.record().lifecycle, GroupLifecycle::Closed(_)) {
            keeper::require_closed_group_source(
                &source_snap,
                &home_group.caller,
                session.as_ref(),
                CARRY,
            )?;
        } else {
            let source_seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
                source_snap.seats().by_session(id)
            })?;
            let source_claimant = keeper::Claimant::of(&home_group.caller, source_seat.as_deref());
            keeper::require(
                &source_snap,
                source_claimant,
                CARRY,
                keeper::Disclose::Nothing,
            )?;
        }
        source_snap
            .requests()
            .list()?
            .into_iter()
            .filter(|request| matches!(request.state, RequestState::Open { .. }))
            .collect::<Vec<_>>()
    } else {
        let source = composition::compose_room(ctx.env, from)?;
        let snapshot = source.store.read_compat()?;
        let source_seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
            snapshot.seats().by_session(id)
        })?;
        let source_claimant = keeper::Claimant::of(&home_group.caller, source_seat.as_deref());
        keeper::require(&snapshot, source_claimant, CARRY, keeper::Disclose::Nothing)?;
        snapshot
            .requests()
            .list()?
            .into_iter()
            .filter(|request| matches!(request.state, RequestState::Open { .. }))
            .collect::<Vec<_>>()
    };

    let now = (ctx.clock)();
    home_group.home.write_group(&home_group.group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let operator = version.operator();
        let roster = grant::require_roster_group_tx(tx)?;
        let seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
            tx.seats().by_session(id)
        })?;
        let claimant = keeper::Claimant::of(&home_group.caller, seat.as_deref());
        keeper::require(tx, claimant, CARRY, keeper::Disclose::Holder)?;
        let mut carried = Vec::new();
        for mut request in open {
            if tx.requests().get(&request.id)?.is_some() {
                continue;
            }
            if let RequestState::Open { holder } = &mut request.state {
                *holder = Some(carried_holder_group(
                    holder.as_deref(),
                    &request.asker,
                    &roster,
                ));
            }
            tx.requests().insert(&request)?;
            let held_by_operator = matches!(
                &request.state,
                RequestState::Open { holder: Some(holder) } if holder == operator
            );
            if held_by_operator {
                operator::mail_group_operator_request(
                    tx, operator, &request, operator, "carried", now, false,
                )?;
            }
            carried.push(request);
        }
        Ok(carried)
    })
}

/// The seat a carry judges in one room/group: the recorded binding of the invoking session there,
/// or, with no session, the name an explicit caller asserts.
///
/// A session never falls back to a named seat: a session with no binding holds none.
fn judged_seat(
    session: Option<&SessionId>,
    caller: &Caller,
    bound: impl FnOnce(&SessionId) -> Result<Option<String>, Error>,
) -> Result<Option<String>, Error> {
    if let Some(session) = session {
        return bound(session);
    }
    Ok(match caller {
        Caller::Session(session) => bound(session)?,
        Caller::Explicit(name) => Some(name.clone()),
        Caller::Admiral | Caller::None => None,
    })
}

/// Choose who holds a carried request inside a versioned platoon-command group.
///
/// Never implicitly carries an unauthorized or former-parent holder across groups: operator-held
/// requests go to `general`; a seat holder is retained only when it is still the group's colonel
/// or remains on the asker's current `reports_to` chain in the destination roster; otherwise the
/// request goes to the destination group's colonel (when the asker is staffed) or to `general`.
fn carried_holder_group(prior: Option<&str>, asker: &str, roster: &[RosterSeat]) -> String {
    match prior {
        None | Some(ADMIRAL | GENERAL) => GENERAL.to_owned(),
        Some(holder) => {
            if let Some(holder_seat) = roster.iter().find(|seat| seat.name == holder) {
                if holder_seat.role == Rank::Colonel.as_str() {
                    return holder.to_owned();
                }
                if let Some(asker_seat) = roster.iter().find(|seat| seat.name == asker)
                    && roster::chain(roster, asker_seat).any(|name| name == holder)
                {
                    return holder.to_owned();
                }
            }
            if roster.iter().any(|seat| seat.name == asker) {
                rule::commander_of(GroupVersion::Platoon, asker, roster)
                    .unwrap_or_else(|| GENERAL.to_owned())
            } else {
                GENERAL.to_owned()
            }
        }
    }
}
