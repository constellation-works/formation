//! Presence policy shared by room operations.

use formation_store::contract::{ADMIRAL, GENERAL, Mailbox, rfc3339};

const PRESENCE_SECONDS: i64 = 90;

/// One seat's mailbox and presence as the group views show it.
#[derive(serde::Serialize)]
pub struct SeatStatus {
    /// Seat name.
    pub name: String,
    /// Envelopes addressed to the seat that no hook has delivered and it has not acknowledged.
    pub undelivered: i64,
    /// Envelopes addressed to the seat that it has not acknowledged, delivered or not.
    pub unacknowledged: i64,
    /// Whether the seat was active within the presence window, or `None` for the operator, who has
    /// no presence.
    pub held: Option<bool>,
    /// When the seat last renewed its presence, as RFC 3339 UTC, or `None` when it never has.
    pub seen: Option<String>,
}

/// Whether a seat last seen at `seen` (0 when never) holds its mailbox at `now`.
pub(crate) fn held(seen: i64, now: i64) -> bool {
    seen > now - PRESENCE_SECONDS
}

/// When a seat was last active, or `None` when it never was.
pub(crate) fn active_at(seen: i64) -> Option<String> {
    (seen > 0).then(|| rfc3339(seen)).flatten()
}

pub(crate) fn mailbox_statuses(mailboxes: Vec<Mailbox>, now: i64) -> Vec<SeatStatus> {
    mailboxes
        .into_iter()
        .map(|mailbox| {
            let held = (!matches!(mailbox.name.as_str(), ADMIRAL | GENERAL))
                .then(|| held(mailbox.seen, now));
            SeatStatus {
                name: mailbox.name,
                undelivered: mailbox.undelivered,
                unacknowledged: mailbox.unacknowledged,
                held,
                seen: active_at(mailbox.seen),
            }
        })
        .collect()
}
