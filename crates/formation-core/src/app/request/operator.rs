//! Operator settlement, reopen and operator-addressed request mail for a group.

use cw_base::Error;
use formation_store::GroupTx;
use formation_store::contract::roster::Rank;
use formation_store::contract::{GENERAL, Request, RequestSettlement, RequestState};
use time::OffsetDateTime;

use super::change;
use super::rule::{self, Failure};
use super::{Action, Change};
use crate::app::grant;
use crate::app::roster::catalog::GroupVersion;
use crate::app::wake;
use crate::composition::{Caller, HomeGroupContext};
use crate::runtime::{self, Ctx};

pub(super) fn is_operator_change(caller: &Caller, change: &Change) -> bool {
    matches!(
        (caller, change),
        (
            _,
            Change::Existing {
                action: Action::Settle {
                    source: Some(_),
                    ..
                } | Action::Reopen { .. },
                ..
            }
        ) | (
            Caller::Admiral,
            Change::Existing {
                action: Action::Settle { .. },
                ..
            }
        )
    )
}

pub(super) fn group_operator_change(
    ctx: &Ctx<'_>,
    home_group: &HomeGroupContext,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    let (request, recipients) = home_group.home.write_group(&home_group.group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let operator = version.operator();
        let roster = grant::require_roster_group_tx(tx)?;
        let (relayed_by, terminal) = if matches!(home_group.caller, Caller::Admiral) {
            (None, true)
        } else {
            let entered = change::joined_group_caller(tx, &home_group.caller)?;
            let seat = grant::find_roster_seat(&roster, &entered)?;
            if seat.role == Rank::Private.as_str() {
                return Err(Failure::PrivateNoSeat.into());
            }
            (Some(entered), false)
        };
        let Change::Existing { id, action } = change else {
            unreachable!()
        };
        let mut request = rule::require_request(&id, tx.requests().get(&id)?)?;
        let now = (ctx.clock)();
        let mut recipients = Vec::new();
        let verb = match action {
            Action::Settle {
                option,
                note,
                source,
            } => {
                if request.class == "grant"
                    && let Some(seat) = &relayed_by
                {
                    grant::require_group_authority_tx(
                        tx,
                        &home_group.caller,
                        seat,
                        "request settle --general",
                    )?;
                }
                if terminal && source.is_some() {
                    return Err(Failure::AdmiralSourceFromTerminal(operator).into());
                }
                if matches!(request.state, RequestState::Settled(_)) {
                    return Err(Failure::Settled(id).into());
                }
                rule::require_option(&request.options, &option)?;
                let source = source
                    .as_deref()
                    .map(|value| rule::text("source", value).map(str::to_owned))
                    .transpose()?;
                request.state = RequestState::Settled(Box::new(RequestSettlement {
                    option,
                    seat: operator.to_owned(),
                    grant_id: None,
                    limit: None,
                    workspaces: Vec::new(),
                    note: change::checked_note(note)?,
                    source,
                    entered_by: relayed_by.clone(),
                    terminal,
                    reopened_by: None,
                    reopened_terminal: false,
                    reopened_at: None,
                    at: now,
                }));
                tx.messages().ack_request(operator, &request.id)?;
                recipients =
                    change::joined_group_settlement_recipients(tx, version, &request, &roster)?;
                "settled"
            }
            Action::Reopen { admiral } => {
                if !terminal && !admiral {
                    return Err(Failure::AdmiralRequired.into());
                }
                let RequestState::Settled(mut settlement) = request.state else {
                    return Err(Failure::NotSettled(id).into());
                };
                if request.asker != operator && tx.seats().active_seen(&request.asker)?.is_some() {
                    recipients.push(request.asker.clone());
                }
                // The seat that settled it, or that relayed the operator's answer.
                let settler = settlement.entered_by.as_ref().unwrap_or(&settlement.seat);
                if settler != operator
                    && *settler != request.asker
                    && tx.seats().active_seen(settler)?.is_some()
                {
                    recipients.push(settler.clone());
                }
                settlement.reopened_by = relayed_by.clone();
                settlement.reopened_terminal = terminal;
                settlement.reopened_at = Some(now);
                request.overturned.push(*settlement);
                request.state = RequestState::Open {
                    holder: Some(operator.to_owned()),
                };
                "reopened"
            }
            Action::Advise { .. } | Action::Pass { .. } => unreachable!(),
        };
        request.updated_at = now;
        tx.requests().update(&request)?;
        // A seat's report of the operator's answer comes from that seat, never from the operator.
        let (sender, action) = match &relayed_by {
            None => (operator, verb.to_owned()),
            Some(seat) => {
                let what = if verb == "settled" {
                    format!("{verb} with the {operator}'s answer")
                } else {
                    format!("{verb} for the {operator}")
                };
                let asked = if *seat == request.asker {
                    " (self-entered)"
                } else {
                    ""
                };
                (seat.as_str(), format!("{what}, relayed by {seat}{asked}"))
            }
        };
        for recipient in &recipients {
            mail_group_operator_request(tx, sender, &request, recipient, &action, now, terminal)?;
        }
        if verb == "reopened" {
            mail_group_operator_request(tx, sender, &request, operator, &action, now, terminal)?;
        }
        Ok((request, recipients))
    })?;
    for recipient in recipients {
        if recipient != GENERAL {
            wake::after_commit(ctx, &recipient, queue);
        }
    }
    Ok(request)
}

pub(super) fn mail_group_operator_request(
    tx: &GroupTx<'_>,
    sender: &str,
    request: &Request,
    recipient: &str,
    action: &str,
    now: OffsetDateTime,
    terminal: bool,
) -> Result<(), Error> {
    let mut sequence = tx.messages().next_receipt()?;
    let id = runtime::reserve_envelope_id(tx, sender, &mut sequence, "request")?;
    let body = format!(
        "Request {} {action}. Run `formation request show {}` for details.",
        request.id, request.id
    );
    let messages = tx.messages();
    let receipt = messages.insert(sender, recipient, &id, &body, now.unix_timestamp())?;
    mark_group_request_message(tx, receipt, &request.id, terminal)
}

fn mark_group_request_message(
    tx: &GroupTx<'_>,
    receipt: i64,
    request_id: &str,
    terminal: bool,
) -> Result<(), Error> {
    let messages = tx.messages();
    messages.mark_request(receipt, request_id)?;
    if terminal {
        messages.mark_terminal(receipt)?;
    }
    Ok(())
}
