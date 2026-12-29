//! Complete a roster command from one snapshot without coupling roster to grant.

use cw_base::Error;
use formation_store::GroupSnapshot;

use super::grant;
use super::roster::{Authority, Command, Dispatch, Outcome, Roster, SeatDetail, legacy, seat};
use crate::composition;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess};

impl App for Roster {
    type Command = Command;

    type Outcome = Outcome;

    fn room_access(cmd: &Command) -> RoomAccess<'_> {
        Roster::room_access(cmd)
    }

    fn audit(cmd: &Command) -> Option<AuditAction> {
        Roster::audit(cmd)
    }

    fn run(ctx: &Ctx<'_>, cmd: Command) -> Result<Outcome, Error> {
        match Roster::dispatch(ctx, cmd)? {
            Dispatch::Ready(outcome) => Ok(outcome),
            Dispatch::Show(id) => show(ctx, &id).map(Box::new).map(Outcome::SeatShown),
            Dispatch::Changed(change) => {
                let group = change.snapshot.group(&change.group_id)?;
                let detail = group_detail(&group, &change.seat, change.at)?;
                Ok(Outcome::SeatMutated(Box::new(change.finish(detail))))
            }
        }
    }
}

fn group_detail(group: &GroupSnapshot<'_>, id: &str, now: i64) -> Result<SeatDetail, Error> {
    let roster = group.roster().seats()?;
    let seat = seat::find_exact_seat(&roster, id, group.record().id.as_str())?;
    let authority = grant::effective_seat_group(group, seat, &roster).and_then(|effective| {
        Ok(Authority {
            settles: format_settles(&effective),
            rule_count: grant::active_rule_count_group(group, seat)?,
        })
    });
    seat::build_seat_detail(group, seat, now, authority)
}

/// Show one seat and its single live brief by exact seat ID.
fn show(ctx: &Ctx<'_>, seat_id: &str) -> Result<SeatDetail, Error> {
    if let Some(room) = legacy::find(ctx.env)? {
        let selected = room.lookup(seat_id, (ctx.clock)().unix_timestamp())?;
        let brief = if let Some(seat) = &selected.roster {
            let snapshot = &room.snapshot;
            let roster = grant::require_roster_snapshot(snapshot)?;
            let authority = grant::effective_seat(snapshot, seat, &roster).and_then(|effective| {
                Ok(Authority {
                    settles: format_settles(&effective),
                    rule_count: grant::active_rule_count(snapshot, seat)?,
                })
            });
            Some(legacy::BriefInputs { roster, authority })
        } else {
            None
        };
        return room.show(selected, brief);
    }
    seat::reject_non_seat_lookup(seat_id)?;
    let (store, group_id) = composition::resolve_home_group(ctx.env, seat::HOME_GROUP)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&group_id)?;
    let now = (ctx.clock)().unix_timestamp();
    group_detail(&group, seat_id, now)
}

fn format_settles(effective: &grant::EffectiveSeat) -> String {
    if effective.settles.is_empty() {
        return "nothing".to_owned();
    }
    effective
        .settles
        .iter()
        .map(|entry| {
            let mut clause = format!("{} ({})", entry.class, entry.workspace);
            if let Some(limit) = &entry.limit {
                clause.push_str(": ");
                clause.push_str(limit);
            }
            clause
        })
        .collect::<Vec<_>>()
        .join("; ")
}
