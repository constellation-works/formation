//! Commit each request change and its envelope together, then run the normal mail wake.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ADMIRAL, GENERAL, GroupLifecycle, Request, RequestAdvice, RequestSettlement, RequestState,
    WorkspaceAuthority,
};
use formation_store::{GroupTx, RosterSeat, SessionId, Tx};
use std::path::Path;
use time::OffsetDateTime;

use super::rule::{self, Failure};
use super::{Action, Change, Open};
use crate::app::grant;
use crate::app::mail::{Outcome as MailOutcome, SeatRef, send};
use crate::app::roster::catalog::GroupVersion;
use crate::app::roster::{chain, keeper};
use crate::app::wake;
use crate::composition::{Caller, HomeGroupContext, MailContext};
use crate::runtime::{Ctx, Target};

/// The command name room/group-authority refusals give for carry-over.
const CARRY: &str = "request carry";

struct Mutation<'a> {
    tx: &'a Tx<'a>,
    version: GroupVersion,
    actor: &'a RosterSeat,
    roster: &'a [RosterSeat],
    now: OffsetDateTime,
}

impl Mutation<'_> {
    fn update(&self, id: &str, action: Action) -> Result<(Request, Vec<String>), Error> {
        let mut request = rule::require_request(id, self.tx.requests().get(id)?)?;
        let operator = self.version.operator();
        let (action, recipients) = match action {
            Action::Advise { option, note } => {
                advise_request(self.actor, &mut request, option, Some(note), self.now)?;
                let recipient = advice_recipient(&request, operator);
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
                let grants =
                    grant::authorizing(self.tx.grants().active()?, self.tx.closure()?.is_some());
                let house = self.tx.grants().house_classes()?;
                settle_request(
                    self.version,
                    self.actor,
                    self.roster,
                    &grants,
                    &house,
                    &mut request,
                    option,
                    note,
                    self.now,
                )?;
                self.tx.messages().ack_request(operator, &request.id)?;
                let recipients =
                    joined_settlement_recipients(self.tx, self.version, &request, self.roster)?;
                ("settled", recipients)
            }
            Action::Settle {
                source: Some(_), ..
            }
            | Action::Reopen { .. } => unreachable!("handled before seat mutations"),
            Action::Pass { option, note } => {
                let recipient = pass_request(
                    self.version,
                    self.actor,
                    self.roster,
                    &mut request,
                    option,
                    note,
                    self.now,
                )?;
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
            resolve_open_holder(self.version, self.actor, self.roster)?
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
            let grants =
                grant::authorizing(self.tx.grants().active()?, self.tx.closure()?.is_some());
            let house = self.tx.grants().house_classes()?;
            settle_request(
                self.version,
                self.actor,
                self.roster,
                &grants,
                &house,
                &mut request,
                option,
                None,
                self.now,
            )?;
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

struct GroupMutation<'a> {
    tx: &'a GroupTx<'a>,
    version: GroupVersion,
    actor: &'a RosterSeat,
    roster: &'a [RosterSeat],
    now: OffsetDateTime,
}

impl GroupMutation<'_> {
    fn update(&self, id: &str, action: Action) -> Result<(Request, Vec<String>), Error> {
        let mut request = rule::require_request(id, self.tx.requests().get(id)?)?;
        let operator = self.version.operator();
        let (action, recipients) = match action {
            Action::Advise { option, note } => {
                advise_request(self.actor, &mut request, option, Some(note), self.now)?;
                let recipient = advice_recipient(&request, operator);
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
                let grants = grant::authorizing(self.tx.grants().active()?, false);
                let house = self.tx.grants().house_classes()?;
                settle_request(
                    self.version,
                    self.actor,
                    self.roster,
                    &grants,
                    &house,
                    &mut request,
                    option,
                    note,
                    self.now,
                )?;
                self.tx.messages().ack_request(operator, &request.id)?;
                let recipients = joined_group_settlement_recipients(
                    self.tx,
                    self.version,
                    &request,
                    self.roster,
                )?;
                ("settled", recipients)
            }
            Action::Settle {
                source: Some(_), ..
            }
            | Action::Reopen { .. } => unreachable!("handled before seat mutations"),
            Action::Pass { option, note } => {
                let recipient = pass_request(
                    self.version,
                    self.actor,
                    self.roster,
                    &mut request,
                    option,
                    note,
                    self.now,
                )?;
                ("passed", recipient.into_iter().collect())
            }
        };

        self.tx.requests().update(&request)?;
        self.notify_all(&request, action, &recipients)?;
        Ok((request, recipients))
    }

    fn open(&self, input: Open, group: &str) -> Result<(Request, Vec<String>), Error> {
        let record = rule::text("record", &input.record)?.to_owned();
        let ask = rule::text("ask", &input.ask)?.to_owned();
        let options = rule::options(&input.options)?;
        rule::require_option(&options, &input.recommendation)?;
        let rulings = self.tx.requests().standing_rulings(&record)?;
        rule::follow_rulings(&record, &rulings, input.after.as_deref())?;

        let workspace = rule::workspace(self.actor, self.roster, input.workspace)?;
        let binds = rule::binds(self.roster, &workspace, input.binds)?;
        let id = format!(
            "req-{}-{}",
            room_label(group),
            self.tx.requests().new_suffix()?
        );
        let holder = if input.settle.is_some() {
            None
        } else {
            resolve_open_holder(self.version, self.actor, self.roster)?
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
            let grants = grant::authorizing(self.tx.grants().active()?, false);
            let house = self.tx.grants().house_classes()?;
            settle_request(
                self.version,
                self.actor,
                self.roster,
                &grants,
                &house,
                &mut request,
                option,
                None,
                self.now,
            )?;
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
        let id = crate::runtime::reserve_group_envelope_id(
            self.tx,
            &self.actor.name,
            &mut sequence,
            "request",
        )?;
        let body = format!(
            "Request {} {action}. Run `formation request show {}` for details.",
            request.id, request.id,
        );
        let (outcome, _) = send::in_group_transaction(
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
            mark_group_request_message(self.tx, receipt, &request.id, false)?;
        }
        Ok(())
    }
}

fn resolve_open_holder(
    version: GroupVersion,
    actor: &RosterSeat,
    roster: &[RosterSeat],
) -> Result<Option<String>, Error> {
    let holder = rule::holder_for(version, actor, roster)?;
    match (version, holder, actor.role.as_str()) {
        (GroupVersion::Legacy, None, "chief") => Ok(Some(ADMIRAL.to_owned())),
        (_, holder, _) => Ok(holder),
    }
}

fn advice_recipient(request: &Request, operator: &str) -> Option<String> {
    match &request.state {
        RequestState::Open { holder }
            if holder.as_deref() != Some(operator)
                && holder.as_deref() != Some(ADMIRAL)
                && holder.as_deref() != Some(GENERAL) =>
        {
            holder.clone()
        }
        RequestState::Open { .. } | RequestState::Settled(_) => None,
    }
}

fn advise_request(
    actor: &RosterSeat,
    request: &mut Request,
    option: String,
    note: Option<String>,
    now: OffsetDateTime,
) -> Result<(), Error> {
    if actor.role == Rank::Private.as_str() {
        return Err(Failure::PrivateNoSeat.into());
    }
    rule::require_option(&request.options, &option)?;
    request.advice.push(RequestAdvice {
        seat: actor.name.clone(),
        option,
        note: checked_note(note)?,
        at: now,
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn settle_request(
    version: GroupVersion,
    actor: &RosterSeat,
    roster: &[RosterSeat],
    grants: &[formation_store::contract::GrantRecord],
    house: &[formation_store::contract::HouseClass],
    request: &mut Request,
    option: String,
    note: Option<String>,
    now: OffsetDateTime,
) -> Result<(), Error> {
    rule::check_not_former_parent(version, actor, request, roster)?;
    let bound: &[String] = &request.binds;
    if bound
        .iter()
        .any(|workspace| workspace == grant::ALL_WORKSPACES)
    {
        return Err(Failure::RoomWideBinding(version.operator()).into());
    }
    let mut covering: Vec<WorkspaceAuthority> = Vec::new();
    for workspace in bound {
        let entry = grant::check_authority_for(
            version,
            actor,
            &request.class,
            workspace,
            roster,
            grants,
            house,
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
        seat: actor.name.clone(),
        grant_id,
        limit,
        workspaces,
        note: checked_note(note)?,
        source: None,
        entered_by: None,
        terminal: false,
        at: now,
    });
    request.updated_at = now;
    Ok(())
}

fn pass_request(
    version: GroupVersion,
    actor: &RosterSeat,
    roster: &[RosterSeat],
    request: &mut Request,
    option: Option<String>,
    note: Option<String>,
    now: OffsetDateTime,
) -> Result<Option<String>, Error> {
    if version.is_platoon() && actor.role == Rank::Private.as_str() {
        return Err(Failure::PrivateNoSeat.into());
    }
    let RequestState::Open { holder } = &request.state else {
        return Err(Failure::Settled(request.id.clone()).into());
    };
    if holder.as_deref() != Some(&actor.name) {
        return Err(Failure::NotHolder(
            actor.name.clone(),
            request.id.clone(),
            holder.as_deref().unwrap_or(version.operator()).to_owned(),
        )
        .into());
    }

    let next_holder = rule::pass_holder_for(version, actor, request, roster)?;
    if let Some(option) = option {
        advise_request(actor, request, option, note, now)?;
    } else if note.is_some() {
        return Err(Failure::NoteRequiresRecommendation.into());
    }
    request.state = RequestState::Open {
        holder: next_holder.clone(),
    };
    request.updated_at = now;
    Ok(next_holder)
}

pub(super) fn run(
    ctx: &Ctx<'_>,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    match ctx.target()? {
        Target::Legacy(room) => run_legacy(ctx, room, change, queue),
        Target::Home(home_group) => run_group(ctx, home_group, change, queue),
    }
}

fn is_operator_change(caller: &Caller, change: &Change) -> bool {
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

fn run_legacy(
    ctx: &Ctx<'_>,
    room: &MailContext,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    if is_operator_change(&room.caller, &change) {
        return admiral_change(ctx, room, change, queue);
    }
    let (request, recipients) = room.store.write(|tx| {
        grant::require_open_tx(tx)?;
        let version = GroupVersion::from_record(tx.group().get()?.as_ref());
        let roster = grant::require_roster_tx(tx)?;
        let name = joined_caller(tx, &room.caller)?;
        let actor = grant::find_roster_seat(&roster, &name)?;
        let mutation = Mutation {
            tx,
            version,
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

fn run_group(
    ctx: &Ctx<'_>,
    home_group: &HomeGroupContext,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    if is_operator_change(&home_group.caller, &change) {
        return group_operator_change(ctx, home_group, change, queue);
    }
    let (request, recipients) = home_group.home.write_group(&home_group.group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let roster = grant::require_roster_group_tx(tx)?;
        let name = joined_group_caller(tx, &home_group.caller)?;
        let actor = grant::find_roster_seat(&roster, &name)?;
        if version.is_platoon() && actor.role == Rank::Private.as_str() {
            return Err(Failure::PrivateNoSeat.into());
        }
        let mutation = GroupMutation {
            tx,
            version,
            actor,
            roster: &roster,
            now: (ctx.clock)(),
        };
        match change {
            Change::Open(input) => mutation.open(input, home_group.group.as_str()),
            Change::Existing { id, action } => mutation.update(&id, action),
        }
    })?;

    for recipient in recipients {
        if recipient != GENERAL {
            wake::after_commit(ctx, &recipient, queue);
        }
    }
    Ok(request)
}

fn joined_settlement_recipients(
    tx: &Tx<'_>,
    version: GroupVersion,
    request: &Request,
    roster: &[RosterSeat],
) -> Result<Vec<String>, Error> {
    let mut recipients = Vec::new();
    for seat in rule::settlement_recipients_for(version, request, roster) {
        if tx.seats().seen(&seat)?.is_some() {
            recipients.push(seat);
        }
    }
    Ok(recipients)
}

fn joined_group_settlement_recipients(
    tx: &GroupTx<'_>,
    version: GroupVersion,
    request: &Request,
    roster: &[RosterSeat],
) -> Result<Vec<String>, Error> {
    let mut recipients = Vec::new();
    for seat in rule::settlement_recipients_for(version, request, roster) {
        if tx.seats().active_seen(&seat)?.is_some() {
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

fn joined_group_caller(tx: &GroupTx<'_>, caller: &Caller) -> Result<String, Error> {
    match caller {
        Caller::Session(session) => tx.seats().by_session(session)?.ok_or_else(|| {
            Failure::UnauthorizedSession(format!(
                "session is not bound to an active seat in group `{}`",
                tx.group_id()
            ))
            .into()
        }),
        Caller::Explicit(name) => {
            if name == Rank::Private.as_str() {
                return Err(Failure::PrivateNoSeat.into());
            }
            if tx.seats().active_seen(name)?.is_none() {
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

fn mail_admiral_request(
    tx: &Tx<'_>,
    operator: &str,
    request: &Request,
    recipient: &str,
    action: &str,
    now: OffsetDateTime,
    terminal: bool,
) -> Result<(), Error> {
    let mut sequence = tx.messages().next_receipt()?;
    let id = crate::runtime::reserve_envelope_id(tx, operator, &mut sequence, "request")?;
    let body = format!(
        "Request {} {action}. Run `formation request show {}` for details.",
        request.id, request.id
    );
    let messages = tx.messages();
    let receipt = messages.insert(operator, recipient, &id, &body, now.unix_timestamp())?;
    mark_request_message(tx, receipt, &request.id, terminal)
}

fn mail_group_operator_request(
    tx: &GroupTx<'_>,
    operator: &str,
    request: &Request,
    recipient: &str,
    action: &str,
    now: OffsetDateTime,
    terminal: bool,
) -> Result<(), Error> {
    let mut sequence = tx.messages().next_receipt()?;
    let id = crate::runtime::reserve_group_envelope_id(tx, operator, &mut sequence, "request")?;
    let body = format!(
        "Request {} {action}. Run `formation request show {}` for details.",
        request.id, request.id
    );
    let messages = tx.messages();
    let receipt = messages.insert(operator, recipient, &id, &body, now.unix_timestamp())?;
    mark_group_request_message(tx, receipt, &request.id, terminal)
}

fn admiral_change(
    ctx: &Ctx<'_>,
    room: &MailContext,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    let (request, recipients) = room.store.write(|tx| {
        grant::require_open_tx(tx)?;
        let version = GroupVersion::from_record(tx.group().get()?.as_ref());
        let operator = version.operator();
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
                request.state = RequestState::Settled(RequestSettlement {
                    option,
                    seat: operator.to_owned(),
                    grant_id: None,
                    limit: None,
                    workspaces: Vec::new(),
                    note: checked_note(note)?,
                    source,
                    entered_by,
                    terminal,
                    at: now,
                });
                tx.messages().ack_request(operator, &request.id)?;
                recipients = joined_settlement_recipients(tx, version, &request, &roster)?;
                "settled"
            }
            Action::Reopen { admiral } => {
                if !terminal && !admiral {
                    return Err(Failure::AdmiralRequired.into());
                }
                let RequestState::Settled(settlement) = request.state else {
                    return Err(Failure::NotSettled(id).into());
                };
                if request.asker != operator && tx.seats().seen(&request.asker)?.is_some() {
                    recipients.push(request.asker.clone());
                }
                if settlement.seat != operator
                    && settlement.seat != request.asker
                    && tx.seats().seen(&settlement.seat)?.is_some()
                {
                    recipients.push(settlement.seat.clone());
                }
                request.overturned.push(settlement);
                request.state = RequestState::Open {
                    holder: Some(operator.to_owned()),
                };
                "reopened"
            }
            Action::Advise { .. } | Action::Pass { .. } => unreachable!(),
        };
        request.updated_at = now;
        tx.requests().update(&request)?;
        for recipient in &recipients {
            mail_admiral_request(tx, operator, &request, recipient, verb, now, terminal)?;
        }
        if verb == "reopened" {
            mail_admiral_request(tx, operator, &request, operator, verb, now, terminal)?;
        }
        Ok((request, recipients))
    })?;
    for recipient in recipients {
        wake::after_commit(ctx, &recipient, queue);
    }
    Ok(request)
}

fn group_operator_change(
    ctx: &Ctx<'_>,
    home_group: &HomeGroupContext,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
    let (request, recipients) = home_group.home.write_group(&home_group.group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let operator = version.operator();
        let roster = grant::require_roster_group_tx(tx)?;
        let (entered_by, terminal) = if matches!(home_group.caller, Caller::Admiral) {
            (None, true)
        } else {
            let entered = joined_group_caller(tx, &home_group.caller)?;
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
                request.state = RequestState::Settled(RequestSettlement {
                    option,
                    seat: operator.to_owned(),
                    grant_id: None,
                    limit: None,
                    workspaces: Vec::new(),
                    note: checked_note(note)?,
                    source,
                    entered_by,
                    terminal,
                    at: now,
                });
                tx.messages().ack_request(operator, &request.id)?;
                recipients = joined_group_settlement_recipients(tx, version, &request, &roster)?;
                "settled"
            }
            Action::Reopen { admiral } => {
                if !terminal && !admiral {
                    return Err(Failure::AdmiralRequired.into());
                }
                let RequestState::Settled(settlement) = request.state else {
                    return Err(Failure::NotSettled(id).into());
                };
                if request.asker != operator && tx.seats().active_seen(&request.asker)?.is_some() {
                    recipients.push(request.asker.clone());
                }
                if settlement.seat != operator
                    && settlement.seat != request.asker
                    && tx.seats().active_seen(&settlement.seat)?.is_some()
                {
                    recipients.push(settlement.seat.clone());
                }
                request.overturned.push(settlement);
                request.state = RequestState::Open {
                    holder: Some(operator.to_owned()),
                };
                "reopened"
            }
            Action::Advise { .. } | Action::Pass { .. } => unreachable!(),
        };
        request.updated_at = now;
        tx.requests().update(&request)?;
        for recipient in &recipients {
            mail_group_operator_request(tx, operator, &request, recipient, verb, now, terminal)?;
        }
        if verb == "reopened" {
            mail_group_operator_request(tx, operator, &request, operator, verb, now, terminal)?;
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

pub(super) fn carry(ctx: &Ctx<'_>, from: &str) -> Result<Vec<Request>, Error> {
    if from.trim().is_empty() {
        return Err(Failure::CarryEndpointsRequired.into());
    }
    match ctx.target()? {
        Target::Legacy(room) => carry_legacy(ctx, room, from),
        Target::Home(home_group) => carry_group(ctx, home_group, from),
    }
}

fn carry_legacy(ctx: &Ctx<'_>, room: &MailContext, from: &str) -> Result<Vec<Request>, Error> {
    if ctx.env.is_cli_v2() {
        if !ctx.env.has_explicit_target() {
            return Err(Failure::CarryEndpointsRequired.into());
        }
        if from == room.room {
            return Err(Failure::CarrySameEndpoint(from.to_owned()).into());
        }
    }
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
        let version = GroupVersion::from_record(tx.group().get()?.as_ref());
        let operator = version.operator();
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
                && holder != GENERAL
                && !roster.iter().any(|seat| seat.name == *holder)
            {
                *holder = carried_holder_legacy(&request.asker, &roster);
            }
            tx.requests().insert(&request)?;
            let held_by_operator = matches!(
                &request.state,
                RequestState::Open { holder: Some(holder) } if holder == operator
            );
            if held_by_operator {
                mail_admiral_request(tx, operator, &request, operator, "carried", now, false)?;
            }
            carried.push(request);
        }
        Ok(carried)
    })
}

fn carry_group(
    ctx: &Ctx<'_>,
    home_group: &HomeGroupContext,
    from: &str,
) -> Result<Vec<Request>, Error> {
    // Cross-group carry always requires explicit named source and destination endpoints.
    if !home_group.explicit_target {
        return Err(Failure::CarryEndpointsRequired.into());
    }
    if from == home_group.group.as_str() {
        return Err(Failure::CarrySameEndpoint(from.to_owned()).into());
    }

    let session = crate::composition::known_session(ctx.env)?;
    // Judge destination before inspecting source, so a refusal discloses nothing from source.
    let dest_home_snap = home_group.home.read()?;
    let dest_snap = dest_home_snap.group(&home_group.group)?;
    if matches!(dest_snap.record().lifecycle, GroupLifecycle::Closed(_)) {
        return Err(cw_base::Error::new(
            cw_base::Kind::Refused,
            "group_state",
            std::io::Error::other("group is closed"),
        ));
    }
    grant::require_roster_group_snapshot(&dest_snap)?;
    let dest_seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
        dest_snap.seats().by_session(id)
    })?;
    if session.is_some() && dest_seat.is_none() {
        return Err(Failure::UnauthorizedSession(
            "session is not bound to an active seat in this group".to_owned(),
        )
        .into());
    }
    let dest_claimant = keeper::Claimant::of(&home_group.caller, dest_seat.as_deref());
    keeper::require(&dest_snap, dest_claimant, CARRY, keeper::Disclose::Holder)?;
    drop(dest_home_snap);

    let open = if let Some((source_home, source_group_id)) =
        crate::composition::compose_named_home_group(ctx.env, from)?
    {
        let source_home_snap = source_home.read()?;
        let source_snap = source_home_snap.group(&source_group_id)?;
        if matches!(source_snap.record().lifecycle, GroupLifecycle::Closed(_)) {
            keeper::require_closed_group_source(
                &source_snap,
                &home_group.caller,
                session.as_ref(),
                CARRY,
            )?;
        } else {
            let source_seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
                source_snap.seats().by_session(id)
            })?;
            let source_claimant = keeper::Claimant::of(&home_group.caller, source_seat.as_deref());
            keeper::require(
                &source_snap,
                source_claimant,
                CARRY,
                keeper::Disclose::Nothing,
            )?;
        }
        source_snap
            .requests()
            .list()?
            .into_iter()
            .filter(|request| matches!(request.state, RequestState::Open { .. }))
            .collect::<Vec<_>>()
    } else {
        let source_env = ctx
            .env
            .clone()
            .with_mail_options(Some(from.to_owned()), None);
        let source = crate::composition::compose_room(&source_env)?;
        let snapshot = source.store.read()?;
        let source_seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
            snapshot.seats().by_session(id)
        })?;
        let source_claimant = keeper::Claimant::of(&home_group.caller, source_seat.as_deref());
        keeper::require(&snapshot, source_claimant, CARRY, keeper::Disclose::Nothing)?;
        snapshot
            .requests()
            .list()?
            .into_iter()
            .filter(|request| matches!(request.state, RequestState::Open { .. }))
            .collect::<Vec<_>>()
    };

    let now = (ctx.clock)();
    home_group.home.write_group(&home_group.group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let operator = version.operator();
        let roster = grant::require_roster_group_tx(tx)?;
        let seat = judged_seat(session.as_ref(), &home_group.caller, |id| {
            tx.seats().by_session(id)
        })?;
        let claimant = keeper::Claimant::of(&home_group.caller, seat.as_deref());
        keeper::require(tx, claimant, CARRY, keeper::Disclose::Holder)?;
        let mut carried = Vec::new();
        for mut request in open {
            if tx.requests().get(&request.id)?.is_some() {
                continue;
            }
            if let RequestState::Open { holder } = &mut request.state {
                *holder = Some(carried_holder_group(
                    holder.as_deref(),
                    &request.asker,
                    &roster,
                ));
            }
            tx.requests().insert(&request)?;
            let held_by_operator = matches!(
                &request.state,
                RequestState::Open { holder: Some(holder) } if holder == operator
            );
            if held_by_operator {
                mail_group_operator_request(
                    tx, operator, &request, operator, "carried", now, false,
                )?;
            }
            carried.push(request);
        }
        Ok(carried)
    })
}

/// The seat a carry judges in one room/group: the recorded binding of the invoking session there,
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

/// Choose who takes an orphaned request during legacy carry-over.
fn carried_holder_legacy(asker: &str, roster: &[RosterSeat]) -> String {
    if !roster.iter().any(|seat| seat.name == asker) {
        return ADMIRAL.to_owned();
    }
    rule::commander_of(GroupVersion::Legacy, asker, roster).unwrap_or_else(|| ADMIRAL.to_owned())
}

/// Choose who holds a carried request inside a versioned platoon-command group.
///
/// Never implicitly carries an unauthorized or former-parent holder across groups: operator-held
/// requests go to `general`; a seat holder is retained only when it is still the group's colonel
/// or remains on the asker's current `reports_to` chain in the destination roster; otherwise the
/// request goes to the destination group's colonel (when the asker is staffed) or to `general`.
fn carried_holder_group(prior: Option<&str>, asker: &str, roster: &[RosterSeat]) -> String {
    match prior {
        None | Some(ADMIRAL | GENERAL) => GENERAL.to_owned(),
        Some(holder) => {
            if let Some(holder_seat) = roster.iter().find(|seat| seat.name == holder) {
                if holder_seat.role == Rank::Colonel.as_str() {
                    return holder.to_owned();
                }
                if let Some(asker_seat) = roster.iter().find(|seat| seat.name == asker)
                    && chain(roster, asker_seat).any(|name| name == holder)
                {
                    return holder.to_owned();
                }
            }
            if roster.iter().any(|seat| seat.name == asker) {
                rule::commander_of(GroupVersion::Platoon, asker, roster)
                    .unwrap_or_else(|| GENERAL.to_owned())
            } else {
                GENERAL.to_owned()
            }
        }
    }
}
