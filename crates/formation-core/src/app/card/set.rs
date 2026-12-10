//! Apply a card patch, with its audit event and notice in the same room transaction.

use cw_base::Error;
use formation_store::Tx;
use formation_store::contract::{ADMIRAL, AuditInput, FiledCard, rfc3339};
use serde::Serialize;
use std::time::Instant;

use super::{Failure, find, grant, rule};
use crate::composition::Caller;
use crate::runtime::{self, AuditAction, Ctx};

/// Result of filing changes to a card.
#[derive(Serialize)]
pub struct Set {
    /// Room name or path.
    pub room: String,
    /// Seat whose card was edited.
    pub seat: String,
    /// Labels set or replaced.
    pub set: Vec<String>,
    /// Labels removed.
    pub removed: Vec<String>,
    /// Labels supplied whose lines already matched.
    pub unchanged: Vec<String>,
    /// Number of filed lines after the command.
    pub lines: usize,
    /// Last edit time, if any.
    pub filed_at: Option<String>,
    /// Caller who last edited the card, if any.
    pub filed_by: Option<String>,
    /// Whether one change notice was stored.
    pub notified: bool,
}

pub(super) fn set(ctx: &Ctx<'_>, seat: &str, bytes: &[u8]) -> Result<Set, Error> {
    let edits = rule::parse(bytes)?;
    let mail = ctx.mail()?;
    let start = Instant::now();
    mail.store.write(|tx| {
        if tx.closure()?.is_some() {
            return Err(Failure::Closed(mail.room.clone()).into());
        }
        let roster = grant::require_roster_tx(tx)?;
        let target = find(&roster, seat)?;
        let caller = resolve_caller(tx, &mail.caller)?;
        let terminal = matches!(mail.caller, Caller::Admiral);
        let caller = caller
            .filter(|caller| terminal || rule::above(&roster, caller, target))
            .ok_or_else(|| Failure::Writer(seat.to_owned()))?;

        let cards = tx.cards();
        let old = cards.get(seat)?;
        let lines = old
            .as_ref()
            .map_or(&[][..], |card: &FiledCard| card.lines.as_slice());
        let patch = rule::prepare(lines, &edits)?;
        let mut outcome = Set {
            room: mail.room.clone(),
            seat: seat.to_owned(),
            set: patch.set.iter().map(|line| line.label.clone()).collect(),
            removed: patch.removed,
            unchanged: patch.unchanged,
            lines: patch.lines,
            filed_at: old.as_ref().and_then(|card| rfc3339(card.filed_at)),
            filed_by: old.map(|card| card.filed_by),
            notified: false,
        };
        if outcome.set.is_empty() && outcome.removed.is_empty() {
            return Ok(outcome);
        }

        let now = (ctx.clock)();
        let at = now.unix_timestamp();
        cards.stamp(seat, at, &caller)?;
        for line in &patch.set {
            cards.set(seat, line)?;
        }
        for label in &outcome.removed {
            cards.remove(seat, label)?;
        }
        outcome.filed_at = rfc3339(at);
        outcome.notified = notify(tx, &outcome, &caller, terminal, at)?;
        let action = AuditAction::new(
            "card set",
            [
                ("set", AuditInput::Labels(outcome.set.clone())),
                ("removed", AuditInput::Labels(outcome.removed.clone())),
            ],
        );
        runtime::record_transaction(ctx, tx, action, &caller, seat, now, start)?;
        outcome.filed_by = Some(caller);
        Ok(outcome)
    })
}

fn resolve_caller(tx: &Tx<'_>, caller: &Caller) -> Result<Option<String>, Error> {
    match caller {
        Caller::Admiral => Ok(Some(ADMIRAL.to_owned())),
        Caller::Explicit(name) => Ok(Some(name.clone())),
        Caller::Session(session) => tx.seats().by_session(session),
        Caller::Join { .. } | Caller::None => Ok(None),
    }
}

fn notify(
    tx: &Tx<'_>,
    outcome: &Set,
    caller: &str,
    terminal: bool,
    at: i64,
) -> Result<bool, Error> {
    if tx.seats().seen(&outcome.seat)?.is_none() {
        return Ok(false);
    }
    let labels = outcome
        .set
        .iter()
        .chain(&outcome.removed)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let body = format!(
        "Your seat card changed: {labels}. Run `formation card show {}` to read it.",
        outcome.seat,
    );
    let messages = tx.messages();
    let mut next = messages.next_receipt()?;
    let id = runtime::reserve_envelope_id(tx, caller, &mut next, "card-set")?;
    let receipt = messages.insert(caller, &outcome.seat, &id, &body, at)?;
    if terminal {
        messages.mark_terminal(receipt)?;
    }
    Ok(true)
}
