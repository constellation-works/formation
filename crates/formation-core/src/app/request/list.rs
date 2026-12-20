//! The room/group request list: filtered, blocking requests first, each with its division chief.

use cw_base::Error;
use formation_store::contract::Request;
use formation_store::{GroupSnapshot, RosterSeat, Snapshot};

use super::{Filter, Listed, Listing, rule};
use crate::app::roster::catalog::GroupVersion;

const CHIEF: &str = "chief";

/// Read the requests that match `filter` from a legacy room snapshot.
pub(super) fn read(snapshot: &Snapshot, filter: Filter) -> Result<Listing, Error> {
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let roster = crate::app::grant::require_roster_snapshot(snapshot)?;
    let requests = super::list_snapshot(snapshot)?;
    build_listing(version, &roster, requests, filter)
}

/// Read the requests that match `filter` from a versioned group snapshot.
pub(super) fn read_group(snapshot: &GroupSnapshot<'_>, filter: Filter) -> Result<Listing, Error> {
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = crate::app::grant::require_roster_group_snapshot(snapshot)?;
    let requests = snapshot.requests().list()?;
    build_listing(version, &roster, requests, filter)
}

fn build_listing(
    version: GroupVersion,
    roster: &[RosterSeat],
    requests: Vec<Request>,
    mut filter: Filter,
) -> Result<Listing, Error> {
    let chief = filter.chief.take();
    let filter = rule::ListFilter::parse(filter)?;
    let by_chief =
        !version.is_platoon() && roster.iter().filter(|seat| seat.role == CHIEF).count() > 1;
    let mut rows: Vec<Listed> = requests
        .into_iter()
        .filter(|request| filter.matches_for(version, request))
        .map(|request| {
            let chief = rule::commander_of(version, &request.asker, roster);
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
