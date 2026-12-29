//! Tells a sender that its mail lies unread at a seat nothing will wake.
//!
//! The reader is the one process that runs through a shift, so it looks for such mail between its
//! probes. It keeps no state of its own: the notice it sent is the record that it was sent.

use formation_store::contract::{GENERAL, GroupSeatState, HookProvider, Undelivered, rfc3339};

use super::Error;
use super::room::RoomTx;
use crate::app::mail::Reach;

/// The name the notices carry as their producing watch. A seat cannot add a watch of this name,
/// because `_` is not allowed in one.
const NOTICE: &str = "unread_mail";

/// How long mail waits at a seat that is away before its sender is told.
const AWAY_SECONDS: i64 = 10 * 60;

/// How long mail waits, and the seat shows no activity, before the sender is told about a seat in
/// a turn. Its mail arrives when the turn ends, however long that takes; a chat that was closed in
/// the middle of a turn also looks like this, and shows no activity again.
const WORKING_SECONDS: i64 = 60 * 60;

/// Mail one notice, as the reader's seat `reader`, to each owner of mail that has waited too long
/// and return the seats that were told.
///
/// An owner is told once for each absence: the oldest waiting receipt names the notice, and that
/// receipt changes only when the seat has read its mail.
pub(super) fn tell_owners(
    tx: &RoomTx<'_, '_>,
    reader: &str,
    now: i64,
) -> Result<Vec<String>, Error> {
    let mut told = Vec::new();
    for mail in tx.undelivered_since(now - AWAY_SECONDS, NOTICE)? {
        if mail.owner == mail.recipient || mail.owner == GENERAL || !tx.active(&mail.owner)? {
            continue;
        }
        let Some((seat, reach)) = tx.reach(&mail.recipient, now)? else {
            continue;
        };
        let overdue = match reach {
            _ if seat.retired_at.is_some() => false,
            // An idle Codex seat does not poll its inbox; mail left undelivered past
            // `AWAY_SECONDS` is overdue even if no wake claim was recorded.
            Reach::Listening => seat.hook_provider == Some(HookProvider::Codex),
            Reach::Working => mail.sent.max(seat.seen) <= now - WORKING_SECONDS,
            Reach::Away => true,
        };
        // No seat can have used this ID: `.` is not allowed in one.
        let id = format!("unread.{}", mail.receipt);
        if !overdue || tx.has_watch_mail_after(mail.receipt, NOTICE, &id)? {
            continue;
        }
        let receipt = tx.insert(reader, &mail.owner, &id, &notice(&mail, &seat, reach), now)?;
        tx.mark_watch(receipt, NOTICE, reader)?;
        told.push(mail.owner);
    }
    Ok(told)
}

fn notice(mail: &Undelivered, seat: &GroupSeatState, reach: Reach) -> String {
    let what = if mail.count == 1 {
        format!("receipt {}", mail.receipt)
    } else {
        format!("{} messages from receipt {}", mail.count, mail.receipt)
    };
    let since = rfc3339(seat.seen)
        .filter(|_| seat.seen > 0)
        .map(|at| format!(" since {at}"))
        .unwrap_or_default();
    if reach == Reach::Working {
        return format!(
            "{} has not read your {what} yet. It is in a turn and has shown no activity{since}. \
             It may still be working and then reads it when the turn ends; its chat may also be \
             closed.",
            mail.recipient
        );
    }
    let wake = match seat.hook_provider {
        Some(HookProvider::Claude) => {
            "Send its chat the line `Formation mail waiting`, or ask your superior to."
        }
        Some(HookProvider::Codex | HookProvider::Antigravity) | None => {
            "Ask your superior to have its chat opened."
        }
    };
    format!(
        "{} has not read your {what}. It is away{since}. {wake}",
        mail.recipient
    )
}
