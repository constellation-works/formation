//! When a seat will read mail that is sent to it now.

use cw_base::Error;
use formation_store::GroupTx;
use formation_store::contract::{GroupSeatState, HookProvider};

use crate::runtime;

/// How long a claimed Codex wake counts as in flight. The queued turn starts within a minute on the
/// tested desktop build.
const WAKE_SECONDS: i64 = 2 * 60;

/// When a seat will read new mail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// It waits for mail, or Formation can wake it.
    Listening,
    /// It is in a turn and reads its mail when the turn ends.
    Working,
    /// Nothing waits for its mail, so somebody has to wake it.
    Away,
}

impl Reach {
    /// The stable token used in every view.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Listening => "listening",
            Self::Working => "working",
            Self::Away => "away",
        }
    }
}

/// The reach of `seat` at `now`, given whether a live hook waiter holds its mailbox and when its
/// oldest undelivered mail was sent.
///
/// Only a Claude seat has a waiter, so its last activity proves nothing once the waiter is gone.
/// An idle Codex seat is woken by the sender once per idle period, and no later send wakes it
/// again. The claim time is not stored: a turn end hands over waiting mail, so the oldest mail at
/// an idle seat is the one that claimed the wake, and its age is the wake's. The others are
/// listening while they poll their inbox.
pub(super) fn of(seat: &GroupSeatState, waiter: bool, waiting: Option<i64>, now: i64) -> Reach {
    let polls = runtime::held(seat.seen, now);
    let waking = waiting.is_some_and(|sent| sent > now - WAKE_SECONDS);
    match (seat.hook_provider, seat.hook_busy) {
        _ if seat.retired_at.is_some() => Reach::Away,
        _ if waiter => Reach::Listening,
        (Some(_), Some(true)) => Reach::Working,
        (Some(HookProvider::Codex), Some(false)) if !seat.wake_requested || waking => {
            Reach::Listening
        }
        (Some(HookProvider::Codex | HookProvider::Claude), _) => Reach::Away,
        (Some(HookProvider::Antigravity) | None, _) if polls => Reach::Listening,
        (Some(HookProvider::Antigravity) | None, _) => Reach::Away,
    }
}

/// Read one seat's state and reach, or `None` when it never joined.
pub(in crate::app) fn read(
    tx: &GroupTx<'_>,
    name: &str,
    now: i64,
) -> Result<Option<(GroupSeatState, Reach)>, Error> {
    let Some(seat) = tx.seats().get(name)? else {
        return Ok(None);
    };
    let waiter = tx.hook_waiter().is_waiting(name, now)?;
    let waiting = tx.messages().oldest_undelivered_sent(name)?;
    let reach = of(&seat, waiter, waiting, now);
    Ok(Some((seat, reach)))
}
