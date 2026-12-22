//! Reporting lines in a roster.

use formation_store::RosterSeat;

/// Names up an applied seat's `reports_to` chain, nearest first, before each is looked up.
///
/// A name no seat holds ends the chain after being yielded. A loop yields names again until the
/// roster's size, which every distinct link of a chain fits within.
pub(in crate::app) fn chain<'a>(
    roster: &'a [RosterSeat],
    seat: &'a RosterSeat,
) -> impl Iterator<Item = &'a str> {
    std::iter::successors(seat.reports_to.as_deref(), move |name| {
        roster
            .iter()
            .find(|entry| entry.name == *name)
            .and_then(|entry| entry.reports_to.as_deref())
    })
    .take(roster.len())
}
