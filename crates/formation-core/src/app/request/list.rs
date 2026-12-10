//! The room's request list: filtered, blocking requests first, each with its asker's chief.

use cw_base::Error;
use formation_store::{RosterSeat, Snapshot};
use std::collections::BTreeSet;

use super::{Filter, Listed, Listing, rule};

const CHIEF: &str = "chief";

/// Read the requests that match `filter`.
///
/// Blocking requests come first, each group newest first. `by_chief` is set when the roster
/// has more than one chief: only then does a request's chief tell a reader anything.
pub(super) fn read(snapshot: &Snapshot, mut filter: Filter) -> Result<Listing, Error> {
    let chief = filter.chief.take();
    let roster = crate::app::grant::require_roster_snapshot(snapshot)?;
    let filter = rule::ListFilter::parse(filter)?;
    let by_chief = roster.iter().filter(|seat| seat.role == CHIEF).count() > 1;
    let mut rows: Vec<Listed> = super::list_snapshot(snapshot)?
        .into_iter()
        .filter(|request| filter.matches(request))
        .map(|request| {
            let chief = chief_of(&request.asker, &roster);
            Listed { request, chief }
        })
        .filter(|row| {
            chief
                .as_deref()
                .is_none_or(|seat| row.chief.as_deref() == Some(seat))
        })
        .collect();
    // A stable sort keeps the newest-first order inside each group.
    rows.sort_by_key(|row| !row.request.blocking);
    Ok(Listing { rows, by_chief })
}

/// The chief of the division the asker belongs to.
///
/// A chief is its own division's chief. Another seat's chief is the first chief up its
/// `reports_to` chain. A room's only chief commands every seat, as request routing does, so an
/// asker the chain does not lead anywhere still has it. With several chiefs an asker outside
/// every division, or no longer in the roster, has none.
fn chief_of(asker: &str, roster: &[RosterSeat]) -> Option<String> {
    let mut chiefs = roster.iter().filter(|seat| seat.role == CHIEF);
    if let (Some(only), None) = (chiefs.next(), chiefs.next()) {
        return Some(only.name.clone());
    }
    let mut visited = BTreeSet::new();
    let mut name = Some(asker);
    while let Some(current) = name {
        if !visited.insert(current) {
            return None;
        }
        let seat = roster.iter().find(|seat| seat.name == current)?;
        if seat.role == CHIEF {
            return Some(seat.name.clone());
        }
        name = seat.reports_to.as_deref();
    }
    None
}
