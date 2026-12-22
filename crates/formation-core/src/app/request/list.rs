//! The room/group request list: filtered, blocking requests first, each with its division chief.

use cw_base::Error;
use formation_store::contract::Request;
use formation_store::{GroupSnapshot, RosterSeat, Snapshot};
use std::collections::BTreeSet;

use super::{Filter, Listed, Listing, rule};
use crate::app::roster::catalog::GroupVersion;

const CHIEF: &str = "chief";

/// Read the requests that match `filter` from a legacy room snapshot.
pub(super) fn read(snapshot: &Snapshot, filter: Filter) -> Result<Listing, Error> {
    let version = GroupVersion::from_store_format(&snapshot.group().store_format()?);
    let roster = crate::app::grant::listed_roster_snapshot(snapshot)?;
    let requests = super::list_snapshot(snapshot)?;
    let joined = snapshot.seats().names()?;
    build_listing(version, &roster, joined, requests, filter)
}

/// Read the requests that match `filter` from a versioned group snapshot.
pub(super) fn read_group(snapshot: &GroupSnapshot<'_>, filter: Filter) -> Result<Listing, Error> {
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = crate::app::grant::require_roster_group_snapshot(snapshot)?;
    let requests = snapshot.requests().list()?;
    let joined = snapshot.seats().list()?.into_iter().map(|seat| seat.name);
    build_listing(version, &roster, joined, requests, filter)
}

fn build_listing(
    version: GroupVersion,
    roster: &[RosterSeat],
    joined: impl IntoIterator<Item = String>,
    requests: Vec<Request>,
    filter: Filter,
) -> Result<Listing, Error> {
    let filter = rule::ListFilter::parse(filter)?;
    let mut seats: BTreeSet<String> = roster.iter().map(|seat| seat.name.clone()).collect();
    seats.extend(joined);
    filter.require_known(version, &seats, &requests)?;
    let by_chief =
        !version.is_platoon() && roster.iter().filter(|seat| seat.role == CHIEF).count() > 1;
    let mut rows: Vec<Listed> = requests
        .into_iter()
        .filter(|request| filter.matches_for(version, request))
        .map(|request| {
            let chief = rule::commander_of(version, &request.asker, roster);
            Listed { request, chief }
        })
        .collect();
    // A stable sort keeps the newest-first order inside each group.
    rows.sort_by_key(|row| !row.request.blocking);
    Ok(Listing { rows, by_chief })
}
