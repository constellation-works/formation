use formation_store::contract::GENERAL;
use formation_store::contract::roster::Rank;
use formation_store::{GroupId, GroupTx, HomeStore};

use super::{ADMIRAL, Error, Outcome, SeatRef, reach, refused, rule, touch_group};
use crate::runtime;
use crate::runtime::presence::active_at;

/// Joined seats named in an `unknown_recipient` refusal.
const LISTED_SEATS: usize = 32;

pub(in crate::app) struct Draft<'a> {
    pub(in crate::app) to: &'a str,
    pub(in crate::app) id: String,
    pub(in crate::app) body: &'a str,
    pub(in crate::app) reply_to: Option<i64>,
}

pub(super) fn commit(
    home: &HomeStore,
    group: &GroupId,
    caller: SeatRef<'_>,
    now: i64,
    draft: Draft<'_>,
) -> Result<(Outcome, bool), Error> {
    validate(&draft)?;
    home.write_group(group, |tx| deliver(tx, caller, now, draft))
}

pub(in crate::app) fn in_transaction(
    tx: &GroupTx<'_>,
    caller: SeatRef<'_>,
    now: i64,
    draft: Draft<'_>,
) -> Result<(Outcome, bool), Error> {
    validate(&draft)?;
    deliver(tx, caller, now, draft)
}

fn validate(draft: &Draft<'_>) -> Result<(), Error> {
    rule::name(draft.to)?;
    rule::name(&draft.id)?;
    rule::body(draft.body)
}

fn deliver(
    tx: &GroupTx<'_>,
    caller: SeatRef<'_>,
    now: i64,
    Draft {
        to,
        id,
        body,
        reply_to,
    }: Draft<'_>,
) -> Result<(Outcome, bool), Error> {
    if to == Rank::Private.as_str() {
        return Err(refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment",
        ));
    }
    if to == ADMIRAL {
        return Err(refused(
            "reserved_seat",
            "`admiral` is not a seat in this group; only the colonel mails `general`",
        ));
    }
    let sender = touch_group(tx, caller, now)?;
    let roster = tx.roster().seats()?;
    if roster
        .iter()
        .find(|seat| seat.name == sender)
        .is_some_and(|seat| seat.role == Rank::Private.as_str())
    {
        return Err(refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment",
        ));
    }

    let (held, recipient, seen) = if to == GENERAL {
        if sender != GENERAL {
            only_colonel_or_direct_answer(tx, &roster, !roster.is_empty(), &sender, reply_to)?;
        }
        (false, None, None)
    } else {
        let Some((seat, state)) =
            reach::read(tx, to, now)?.filter(|(seat, _)| seat.retired_at.is_none())
        else {
            return Err(unknown_recipient(tx, to));
        };
        let held = runtime::held(seat.seen, now);
        (held, Some(state), active_at(seat.seen))
    };

    let messages = tx.messages();
    if let Some(prior) = messages.prior_delivery(&sender, &id)? {
        if prior.recipient == to && prior.body == body && prior.reply_to == reply_to {
            return Ok((
                Outcome::Sent {
                    id,
                    receipt: prior.receipt,
                    held,
                    recipient,
                    seen,
                },
                false,
            ));
        }
        return Err(refused(
            "message_conflict",
            "message ID already used with different content, recipient or reply receipt",
        ));
    }

    if let Some(reply_to) = reply_to {
        let participant = (!matches!(caller, SeatRef::Admiral)).then_some(sender.as_str());
        if !messages.can_reply_to(reply_to, participant)? {
            return Err(refused(
                "invalid_reply_receipt",
                format!("cannot reply to receipt {reply_to}; choose a receipt from your mail log"),
            ));
        }
    }

    let receipt = messages.insert(&sender, to, &id, body, now)?;
    if let Some(reply_to) = reply_to {
        messages.mark_reply(receipt, reply_to)?;
    }
    if matches!(caller, SeatRef::Admiral) {
        messages.mark_terminal(receipt)?;
    }
    let sent = Outcome::Sent {
        id,
        receipt,
        held,
        recipient,
        seen,
    };
    Ok((sent, true))
}

/// Only the colonel initiates mail to the general in a group; another seat may reply
/// in place only with `--re <receipt>` answering a direct non-request question sent by `general`
/// to that seat.
fn only_colonel_or_direct_answer(
    tx: &GroupTx<'_>,
    roster: &[formation_store::RosterSeat],
    roster_applied: bool,
    sender: &str,
    reply_to: Option<i64>,
) -> Result<(), Error> {
    if !roster_applied {
        return Err(refused(
            "no_roster",
            "no roster applied to this group, so it has no colonel to mail the general",
        ));
    }
    if roster
        .iter()
        .any(|seat| seat.name == sender && seat.role == Rank::Colonel.as_str())
    {
        return Ok(());
    }
    if let Some(receipt) = reply_to
        && let Some((msg_sender, msg_recipient, request_id)) =
            tx.messages().message_reply_target(receipt)?
        && msg_sender == GENERAL
        && msg_recipient == sender
        && request_id.is_none()
    {
        return Ok(());
    }
    Err(refused(
        "general_via_colonel",
        "only the colonel brings new decisions or mail to the general; open a request with \
         `formation request open` instead, or reply with `--re <receipt>` only to a direct \
         question from the general",
    ))
}

/// Only the active seat holding the colonel's rank in the roster brings new mail to the general.
pub(in crate::app) fn only_the_colonel(tx: &GroupTx<'_>, sender: &str) -> Result<(), Error> {
    let mut roster = tx.roster().seats()?;
    // Whether a roster was applied must be settled before an inactive sender is
    // filtered out: filtering a sole retired colonel would otherwise leave an
    // empty roster and misreport the refusal as `no_roster`.
    let roster_applied = !roster.is_empty();
    if tx.seats().active_seen(sender)?.is_none() {
        roster.retain(|seat| seat.name != sender);
    }
    only_colonel_or_direct_answer(tx, &roster, roster_applied, sender, None)
}

pub(in crate::app) fn unknown_recipient(tx: &GroupTx<'_>, to: &str) -> Error {
    let joined = match tx.seats().active_names(LISTED_SEATS + 1) {
        Ok(joined) => joined,
        Err(error) => return error,
    };
    let more = joined.len() > LISTED_SEATS;
    let mut joined = joined;
    joined.truncate(LISTED_SEATS);
    let more = if more { " and more" } else { "" };
    refused(
        "unknown_recipient",
        format!(
            "{to} is not an active seat in this group; joined seats: {}{more}",
            joined.join(", ")
        ),
    )
}
