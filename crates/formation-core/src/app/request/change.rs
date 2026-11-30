//! Commit each request change and its envelope together, then run the normal mail wake.

use cw_base::Error;
use formation_store::contract::{ADMIRAL, Request, RequestAdvice, RequestSettlement, RequestState};
use formation_store::{RosterSeat, Tx};
use std::path::Path;
use time::OffsetDateTime;

use super::rule::{self, Failure};
use super::{Action, Change, Open};
use crate::app::grant;
use crate::app::mail::{Outcome as MailOutcome, SeatRef, send};
use crate::app::wake;
use crate::composition::Caller;
use crate::runtime::Ctx;

struct Mutation<'a> {
    tx: &'a Tx<'a>,
    actor: &'a RosterSeat,
    roster: &'a [RosterSeat],
    now: OffsetDateTime,
}

impl Mutation<'_> {
    fn update(&self, id: &str, action: Action) -> Result<(Request, Option<String>), Error> {
        let mut request = rule::require_request(id, self.tx.requests().get(id)?)?;
        let (action, recipient) = match action {
            Action::Advise { option, note } => {
                self.advise(&mut request, option, Some(note))?;
                let recipient = match &request.state {
                    RequestState::Open { holder } if holder.as_deref() != Some(ADMIRAL) => {
                        holder.clone()
                    }
                    RequestState::Open { .. } | RequestState::Settled(_) => None,
                };
                ("received advice", recipient)
            }
            Action::Settle {
                option,
                note,
                source: None,
            } => {
                if matches!(request.state, RequestState::Settled(_)) {
                    return Err(Failure::Settled(request.id).into());
                }
                self.settle(&mut request, option, note)?;
                self.tx.messages().ack_request(ADMIRAL, &request.id)?;
                ("settled", Some(request.asker.clone()))
            }
            Action::Settle {
                source: Some(_), ..
            }
            | Action::Reopen { .. } => unreachable!("handled before seat mutations"),
            Action::Pass { option, note } => {
                let recipient = self.pass(&mut request, option, note)?;
                ("passed", recipient)
            }
        };

        self.tx.requests().update(&request)?;
        self.notify(&request, action, recipient.as_deref())?;
        Ok((request, recipient))
    }

    fn open(&self, input: Open, room: &str) -> Result<(Request, Option<String>), Error> {
        let record = rule::text("record", &input.record)?.to_owned();
        let ask = rule::text("ask", &input.ask)?.to_owned();
        let options = rule::options(&input.options)?;
        rule::require_option(&options, &input.recommendation)?;

        let workspace = rule::workspace(self.actor, self.roster, input.workspace)?;
        let id = format!(
            "req-{}-{}",
            room_label(room),
            self.tx.requests().new_suffix()?
        );
        let holder = if input.settle.is_some() {
            None
        } else {
            let holder = rule::holder(self.actor, self.roster)?;
            match (holder, self.actor.role.as_str()) {
                (None, "chief") => Some(ADMIRAL.to_owned()),
                (holder, _) => holder,
            }
        };
        let mut request = Request {
            id,
            asker: self.actor.name.clone(),
            class: input.class,
            workspace,
            record,
            ask,
            options,
            recommendation: input.recommendation,
            blocking: input.blocking,
            opened_at: self.now,
            updated_at: self.now,
            state: RequestState::Open {
                holder: holder.clone(),
            },
            advice: Vec::new(),
            overturned: Vec::new(),
        };
        let (action, recipient) = if let Some(option) = input.settle {
            self.settle(&mut request, option, None)?;
            ("opened and settled", Some(request.asker.clone()))
        } else {
            grant::validate_class(
                &request.class,
                &self.tx.grants().active()?,
                &self.tx.grants().house_classes()?,
            )?;
            ("opened", holder)
        };

        self.tx.requests().insert(&request)?;
        self.notify(&request, action, recipient.as_deref())?;
        Ok((request, recipient))
    }

    fn advise(
        &self,
        request: &mut Request,
        option: String,
        note: Option<String>,
    ) -> Result<(), Error> {
        rule::require_option(&request.options, &option)?;
        request.advice.push(RequestAdvice {
            seat: self.actor.name.clone(),
            option,
            note: checked_note(note)?,
            at: self.now,
        });
        Ok(())
    }

    fn settle(
        &self,
        request: &mut Request,
        option: String,
        note: Option<String>,
    ) -> Result<(), Error> {
        let entry = grant::check_authority(
            self.actor,
            &request.class,
            &request.workspace,
            self.roster,
            &self.tx.grants().active()?,
            &self.tx.grants().house_classes()?,
        )?;
        rule::require_option(&request.options, &option)?;
        request.state = RequestState::Settled(RequestSettlement {
            option,
            seat: self.actor.name.clone(),
            grant_id: entry.grant_id,
            limit: entry.limit,
            note: checked_note(note)?,
            source: None,
            entered_by: None,
            terminal: false,
            at: self.now,
        });
        request.updated_at = self.now;
        Ok(())
    }

    fn pass(
        &self,
        request: &mut Request,
        option: Option<String>,
        note: Option<String>,
    ) -> Result<Option<String>, Error> {
        let RequestState::Open { holder } = &request.state else {
            return Err(Failure::Settled(request.id.clone()).into());
        };
        if holder.as_deref() != Some(&self.actor.name) {
            return Err(Failure::NotHolder(
                self.actor.name.clone(),
                request.id.clone(),
                holder.as_deref().unwrap_or(ADMIRAL).to_owned(),
            )
            .into());
        }

        let next_holder = match (self.actor.reports_to.clone(), self.actor.role.as_str()) {
            (None, "chief") => Some(ADMIRAL.to_owned()),
            (None, _) => {
                return Err(Failure::ParentRequired(
                    self.actor.name.clone(),
                    self.actor.role.clone(),
                )
                .into());
            }
            (Some(parent), _) => Some(parent),
        };
        if let Some(option) = option {
            self.advise(request, option, note)?;
        } else if note.is_some() {
            return Err(Failure::NoteRequiresRecommendation.into());
        }
        request.state = RequestState::Open {
            holder: next_holder.clone(),
        };
        request.updated_at = self.now;
        Ok(next_holder)
    }

    fn notify(&self, request: &Request, action: &str, to: Option<&str>) -> Result<(), Error> {
        let Some(to) = to else {
            return Ok(());
        };
        let id = next_request_message_id(self.tx, &self.actor.name)?;
        let body = format!(
            "Request {} {action}. Run `formation request show {}` for details.",
            request.id, request.id,
        );
        let (outcome, _) = send::in_transaction(
            self.tx,
            SeatRef::Name(&self.actor.name),
            self.now.unix_timestamp(),
            send::Draft {
                to,
                id,
                body: &body,
                reply_to: None,
            },
        )?;
        if let MailOutcome::Sent { receipt, .. } = outcome {
            mark_request_message(self.tx, receipt, &request.id, false)?;
        }
        Ok(())
    }
}

pub(super) fn run(
    ctx: &Ctx<'_>,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    let room = ctx.mail()?;
    if matches!(
        (&room.caller, &change),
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
    ) {
        return admiral_change(ctx, change, queue);
    }
    let (request, recipient) = room.store.write(|tx| {
        let roster = grant::require_roster_tx(tx)?;
        let name = joined_caller(tx, &room.caller)?;
        let actor = grant::find_roster_seat(&roster, &name)?;
        let mutation = Mutation {
            tx,
            actor,
            roster: &roster,
            now: (ctx.clock)(),
        };
        match change {
            Change::Open(input) => mutation.open(input, &room.room),
            Change::Existing { id, action } => mutation.update(&id, action),
        }
    })?;

    if let Some(recipient) = recipient {
        wake::after_commit(ctx, &recipient, queue);
    }
    Ok(request)
}

fn joined_caller(tx: &Tx<'_>, caller: &Caller) -> Result<String, Error> {
    match caller {
        Caller::Session(session) => tx
            .seats()
            .by_session(session)?
            .ok_or_else(|| Failure::SeatRequired.into()),
        Caller::Explicit(name) => {
            if tx.seats().seen(name)?.is_none() {
                return Err(Failure::UnjoinedSeat(name.clone()).into());
            }
            Ok(name.clone())
        }
        Caller::None | Caller::Admiral | Caller::Join { .. } => Err(Failure::SeatRequired.into()),
    }
}

fn room_label(room: &str) -> String {
    Path::new(room)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("room")
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_') {
                letter
            } else {
                '-'
            }
        })
        .collect()
}

fn checked_note(note: Option<String>) -> Result<Option<String>, Error> {
    note.as_deref()
        .map(|value| rule::text("note", value).map(str::to_owned))
        .transpose()
}

fn next_request_message_id(tx: &Tx<'_>, sender: &str) -> Result<String, Error> {
    let messages = tx.messages();
    let mut sequence = messages.next_receipt()?;
    loop {
        let id = format!("request-{sequence}");
        if messages.prior_delivery(sender, &id)?.is_none() {
            return Ok(id);
        }
        sequence = sequence
            .checked_add(1)
            .ok_or(Failure::MailIdentifierExhausted)?;
    }
}

fn mark_request_message(
    tx: &Tx<'_>,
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

fn mail_admiral_request(
    tx: &Tx<'_>,
    request: &Request,
    recipient: &str,
    action: &str,
    now: OffsetDateTime,
    terminal: bool,
) -> Result<(), Error> {
    let id = next_request_message_id(tx, ADMIRAL)?;
    let body = format!(
        "Request {} {action}. Run `formation request show {}` for details.",
        request.id, request.id
    );
    let messages = tx.messages();
    let receipt = messages.insert(ADMIRAL, recipient, &id, &body, now.unix_timestamp())?;
    mark_request_message(tx, receipt, &request.id, terminal)
}

/// Give a carried request the admiral holds the inbox envelope the room already stores for it.
fn mail_carried_to_admiral(
    tx: &Tx<'_>,
    request: &Request,
    sender: &str,
    now: OffsetDateTime,
) -> Result<(), Error> {
    let id = next_request_message_id(tx, sender)?;
    let body = format!(
        "Request {} carried. Run `formation request show {}` for details.",
        request.id, request.id
    );
    let receipt = tx
        .messages()
        .insert(sender, ADMIRAL, &id, &body, now.unix_timestamp())?;
    mark_request_message(tx, receipt, &request.id, false)
}

fn admiral_change(
    ctx: &Ctx<'_>,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    let room = ctx.mail()?;
    let (request, recipients) = room.store.write(|tx| {
        let roster = grant::require_roster_tx(tx)?;
        let (entered_by, terminal) = if matches!(room.caller, Caller::Admiral) {
            (None, true)
        } else {
            let entered = joined_caller(tx, &room.caller)?;
            grant::find_roster_seat(&roster, &entered)?;
            (Some(entered), false)
        };
        let Change::Existing { id, action } = change else {
            unreachable!()
        };
        let mut request = rule::require_request(&id, tx.requests().get(&id)?)?;
        let now = (ctx.clock)();
        let mut recipients = vec![request.asker.clone()];
        let verb = match action {
            Action::Settle {
                option,
                note,
                source,
            } => {
                if terminal && source.is_some() {
                    return Err(Failure::AdmiralSourceFromTerminal.into());
                }
                if matches!(request.state, RequestState::Settled(_)) {
                    return Err(Failure::Settled(id).into());
                }
                rule::require_option(&request.options, &option)?;
                let source = source
                    .as_deref()
                    .map(|value| rule::text("source", value).map(str::to_owned))
                    .transpose()?;
                request.state = RequestState::Settled(RequestSettlement {
                    option,
                    seat: ADMIRAL.to_owned(),
                    grant_id: None,
                    limit: None,
                    note: checked_note(note)?,
                    source,
                    entered_by,
                    terminal,
                    at: now,
                });
                tx.messages().ack_request(ADMIRAL, &request.id)?;
                "settled"
            }
            Action::Reopen { admiral } => {
                if !terminal && !admiral {
                    return Err(Failure::AdmiralRequired.into());
                }
                let RequestState::Settled(settlement) = request.state else {
                    return Err(Failure::NotSettled(id).into());
                };
                if settlement.seat != ADMIRAL && settlement.seat != request.asker {
                    recipients.push(settlement.seat.clone());
                }
                request.overturned.push(settlement);
                request.state = RequestState::Open {
                    holder: Some(ADMIRAL.to_owned()),
                };
                "reopened"
            }
            Action::Advise { .. } | Action::Pass { .. } => unreachable!(),
        };
        request.updated_at = now;
        tx.requests().update(&request)?;
        for recipient in &recipients {
            mail_admiral_request(tx, &request, recipient, verb, now, terminal)?;
        }
        if verb == "reopened" {
            mail_admiral_request(tx, &request, ADMIRAL, verb, now, terminal)?;
        }
        Ok((request, recipients))
    })?;
    for recipient in recipients {
        wake::after_commit(ctx, &recipient, queue);
    }
    Ok(request)
}

pub(super) fn carry(ctx: &Ctx<'_>, from: &str) -> Result<Vec<Request>, Error> {
    let source_env = ctx
        .env
        .clone()
        .with_mail_options(Some(from.to_owned()), None);
    let source = crate::composition::compose_room(&source_env)?;
    let snapshot = source.store.read()?;
    let open: Vec<_> = snapshot
        .requests()
        .list()?
        .into_iter()
        .filter(|request| matches!(request.state, RequestState::Open { .. }))
        .collect();
    drop(snapshot);
    let room = ctx.mail()?;
    let now = (ctx.clock)();
    room.store.write(|tx| {
        let roster = grant::require_roster_tx(tx)?;
        let chief = roster
            .iter()
            .find(|seat| seat.role == "chief")
            .ok_or(Failure::NoChief)?;
        let mut carried = Vec::new();
        for mut request in open {
            if tx.requests().get(&request.id)?.is_some() {
                continue;
            }
            if let RequestState::Open {
                holder: Some(holder),
            } = &mut request.state
                && holder != ADMIRAL
                && !roster.iter().any(|seat| seat.name == *holder)
            {
                *holder = chief.name.clone();
            }
            tx.requests().insert(&request)?;
            let held_by_admiral = matches!(
                &request.state,
                RequestState::Open { holder: Some(holder) } if holder == ADMIRAL
            );
            if held_by_admiral {
                mail_carried_to_admiral(tx, &request, &chief.name, now)?;
            }
            carried.push(request);
        }
        Ok(carried)
    })
}
