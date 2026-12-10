//! The room's request list: filtered, blocking requests first, each with its asker's chief.

use cw_base::Error;
use formation_store::Snapshot;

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
            let chief = rule::chief_of(&request.asker, &roster);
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
