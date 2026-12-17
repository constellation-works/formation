//! Commit each request change and its envelope together, then run the normal mail wake.

use cw_base::Error;
use formation_store::contract::{
    ADMIRAL, Request, RequestAdvice, RequestSettlement, RequestState, WorkspaceAuthority,
};
use formation_store::{RosterSeat, SessionId, Tx};
use std::path::Path;
use time::OffsetDateTime;

use super::rule::{self, Failure};
use super::{Action, Change, Open};
use crate::app::grant;
use crate::app::mail::{Outcome as MailOutcome, SeatRef, send};
use crate::app::roster::keeper;
use crate::app::wake;
use crate::composition::Caller;
use crate::runtime::Ctx;

/// The command name room-authority refusals give for carry-over.
const CARRY: &str = "request carry";

struct Mutation<'a> {
    tx: &'a Tx<'a>,
    actor: &'a RosterSeat,
    roster: &'a [RosterSeat],
    now: OffsetDateTime,
}

impl Mutation<'_> {
    fn update(&self, id: &str, action: Action) -> Result<(Request, Vec<String>), Error> {
        let mut request = rule::require_request(id, self.tx.requests().get(id)?)?;
        let (action, recipients) = match action {
            Action::Advise { option, note } => {
                self.advise(&mut request, option, Some(note))?;
                let recipient = match &request.state {
                    RequestState::Open { holder } if holder.as_deref() != Some(ADMIRAL) => {
                        holder.clone()
                    }
                    RequestState::Open { .. } | RequestState::Settled(_) => None,
                };
                ("received advice", recipient.into_iter().collect())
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
                let recipients = joined_settlement_recipients(self.tx, &request, self.roster)?;
                ("settled", recipients)
            }
            Action::Settle {
                source: Some(_), ..
            }
            | Action::Reopen { .. } => unreachable!("handled before seat mutations"),
            Action::Pass { option, note } => {
                let recipient = self.pass(&mut request, option, note)?;
                ("passed", recipient.into_iter().collect())
            }
        };

        self.tx.requests().update(&request)?;
        self.notify_all(&request, action, &recipients)?;
        Ok((request, recipients))
    }

    fn open(&self, input: Open, room: &str) -> Result<(Request, Vec<String>), Error> {
        let record = rule::text("record", &input.record)?.to_owned();
        let ask = rule::text("ask", &input.ask)?.to_owned();
        let options = rule::options(&input.options)?;
        rule::require_option(&options, &input.recommendation)?;
        // Before routing, so a refused open reaches nobody.
        let rulings = self.tx.requests().standing_rulings(&record)?;
        rule::follow_rulings(&record, &rulings, input.after.as_deref())?;

        let workspace = rule::workspace(self.actor, self.roster, input.workspace)?;
        let binds = rule::binds(self.roster, &workspace, input.binds)?;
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
            binds,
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
        let (action, recipients) = if let Some(option) = input.settle {
            self.settle(&mut request, option, None)?;
            ("opened and settled", vec![request.asker.clone()])
        } else {
            grant::validate_class(
                &request.class,
                &self.tx.grants().active()?,
                &self.tx.grants().house_classes()?,
            )?;
            ("opened", holder.into_iter().collect())
        };

        self.tx.requests().insert(&request)?;
        self.notify_all(&request, action, &recipients)?;
        Ok((request, recipients))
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
        let grants = grant::authorizing(self.tx.grants().active()?, self.tx.closure()?.is_some());
        let house = self.tx.grants().house_classes()?;
        let bound: &[String] = &request.binds;
        if bound
            .iter()
            .any(|workspace| workspace == grant::ALL_WORKSPACES)
        {
            return Err(Failure::RoomWideBinding.into());
        }
        let mut covering: Vec<WorkspaceAuthority> = Vec::new();
        for workspace in bound {
            let entry = grant::check_authority(
                self.actor,
                &request.class,
                workspace,
                self.roster,
                &grants,
                &house,
            )?;
            covering.push(WorkspaceAuthority {
                workspace: workspace.clone(),
                grant_id: entry.grant_id,
                limit: entry.limit,
            });
        }
        rule::require_option(&request.options, &option)?;
        // Workspace order, not binding order, so the same authority records the same way.
        covering.sort_by(|left, right| left.workspace.cmp(&right.workspace));
        covering.dedup_by(|later, earlier| later.workspace == earlier.workspace);
        let grant_id = covering.iter().filter_map(|entry| entry.grant_id).min();
        let mut limits: Vec<&str> = Vec::new();
        for limit in covering.iter().filter_map(|entry| entry.limit.as_deref()) {
            if !limits.contains(&limit) {
                limits.push(limit);
            }
        }
        let limit = (!limits.is_empty()).then(|| limits.join("; "));
        let workspaces = if covering.len() > 1 {
            covering
        } else {
            Vec::new()
        };
        request.state = RequestState::Settled(RequestSettlement {
            option,
            seat: self.actor.name.clone(),
            grant_id,
            limit,
            workspaces,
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

    fn notify_all(
        &self,
        request: &Request,
        action: &str,
        recipients: &[String],
    ) -> Result<(), Error> {
        for to in recipients {
            self.notify(request, action, to)?;
        }
        Ok(())
    }

    fn notify(&self, request: &Request, action: &str, to: &str) -> Result<(), Error> {
        let mut sequence = self.tx.messages().next_receipt()?;
        let id = crate::runtime::reserve_envelope_id(
            self.tx,
            &self.actor.name,
            &mut sequence,
            "request",
        )?;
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
    let (request, recipients) = room.store.write(|tx| {
        grant::require_open_tx(tx)?;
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

    for recipient in recipients {
        wake::after_commit(ctx, &recipient, queue);
    }
    Ok(request)
}

fn joined_settlement_recipients(
    tx: &Tx<'_>,
    request: &Request,
    roster: &[RosterSeat],
) -> Result<Vec<String>, Error> {
    let mut recipients = Vec::new();
    for seat in rule::settlement_recipients(request, roster) {
        if tx.seats().seen(&seat)?.is_some() {
            recipients.push(seat);
        }
    }
    Ok(recipients)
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
    let mut sequence = tx.messages().next_receipt()?;
    let id = crate::runtime::reserve_envelope_id(tx, ADMIRAL, &mut sequence, "request")?;
    let body = format!(
        "Request {} {action}. Run `formation request show {}` for details.",
        request.id, request.id
    );
    let messages = tx.messages();
    let receipt = messages.insert(ADMIRAL, recipient, &id, &body, now.unix_timestamp())?;
    mark_request_message(tx, receipt, &request.id, terminal)
}

fn admiral_change(
    ctx: &Ctx<'_>,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    let room = ctx.mail()?;
    let (request, recipients) = room.store.write(|tx| {
        grant::require_open_tx(tx)?;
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
        let mut recipients = Vec::new();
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
                    workspaces: Vec::new(),
                    note: checked_note(note)?,
                    source,
                    entered_by,
                    terminal,
                    at: now,
                });
                tx.messages().ack_request(ADMIRAL, &request.id)?;
                recipients = joined_settlement_recipients(tx, &request, &roster)?;
                "settled"
            }
            Action::Reopen { admiral } => {
                if !terminal && !admiral {
                    return Err(Failure::AdmiralRequired.into());
                }
                let RequestState::Settled(settlement) = request.state else {
                    return Err(Failure::NotSettled(id).into());
                };
                if request.asker != ADMIRAL && tx.seats().seen(&request.asker)?.is_some() {
                    recipients.push(request.asker.clone());
                }
                if settlement.seat != ADMIRAL
                    && settlement.seat != request.asker
                    && tx.seats().seen(&settlement.seat)?.is_some()
                {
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
    let room = ctx.mail()?;
    // A call from a known session is judged by that session's recorded binding in each room,
    // whatever seat the call names: `--as` never lends a seat the session does not hold.
    let session = crate::composition::known_session(ctx.env)?;
    // Judge the destination before the source is opened, so a refusal reads nothing from it.
    let snapshot = room.store.read()?;
    grant::require_open_snapshot(&snapshot)?;
    grant::require_roster_snapshot(&snapshot)?;
    let seat = judged_seat(session.as_ref(), &room.caller, |id| {
        snapshot.seats().by_session(id)
    })?;
    let claimant = keeper::Claimant::of(&room.caller, seat.as_deref());
    keeper::require(&snapshot, claimant, CARRY, keeper::Disclose::Holder)?;
    drop(snapshot);

    let source_env = ctx
        .env
        .clone()
        .with_mail_options(Some(from.to_owned()), None);
    let source = crate::composition::compose_room(&source_env)?;
    // Judge the source under its own records: a session holds there only the seat it is bound
    // to there. The open requests come from the same snapshot the check passed on.
    let snapshot = source.store.read()?;
    let source_seat = judged_seat(session.as_ref(), &room.caller, |id| {
        snapshot.seats().by_session(id)
    })?;
    let source_claimant = keeper::Claimant::of(&room.caller, source_seat.as_deref());
    keeper::require(&snapshot, source_claimant, CARRY, keeper::Disclose::Nothing)?;
    let open: Vec<_> = snapshot
        .requests()
        .list()?
        .into_iter()
        .filter(|request| matches!(request.state, RequestState::Open { .. }))
        .collect();
    drop(snapshot);
    let now = (ctx.clock)();
    room.store.write(|tx| {
        grant::require_open_tx(tx)?;
        let roster = grant::require_roster_tx(tx)?;
        let seat = judged_seat(session.as_ref(), &room.caller, |id| {
            tx.seats().by_session(id)
        })?;
        let claimant = keeper::Claimant::of(&room.caller, seat.as_deref());
        keeper::require(tx, claimant, CARRY, keeper::Disclose::Holder)?;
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
                *holder = carried_holder(&request.asker, &roster);
            }
            tx.requests().insert(&request)?;
            let held_by_admiral = matches!(
                &request.state,
                RequestState::Open { holder: Some(holder) } if holder == ADMIRAL
            );
            if held_by_admiral {
                mail_admiral_request(tx, &request, ADMIRAL, "carried", now, false)?;
            }
            carried.push(request);
        }
        Ok(carried)
    })
}

/// The seat a carry judges in one room: the recorded binding of the invoking session there,
/// or, with no session, the name an explicit caller asserts.
///
/// A session never falls back to a named seat: a session with no binding holds none.
fn judged_seat(
    session: Option<&SessionId>,
    caller: &Caller,
    bound: impl FnOnce(&SessionId) -> Result<Option<String>, Error>,
) -> Result<Option<String>, Error> {
    if let Some(session) = session {
        return bound(session);
    }
    Ok(match caller {
        Caller::Session(session) => bound(session)?,
        Caller::Explicit(name) => Some(name.clone()),
        Caller::Admiral | Caller::None | Caller::Join { .. } => None,
    })
}

/// Choose who takes an orphaned request during carry-over.
///
/// An asker still on the new roster hands the request to the chief of its division (its
/// `reports_to` chain, or the room's sole chief). When the asker left too, or sits under no
/// chief in the new roster, the request goes to the admiral.
fn carried_holder(asker: &str, roster: &[RosterSeat]) -> String {
    if !roster.iter().any(|seat| seat.name == asker) {
        return ADMIRAL.to_owned();
    }
    rule::chief_of(asker, roster).unwrap_or_else(|| ADMIRAL.to_owned())
}
