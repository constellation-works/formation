//! Seat-initiated single-group request mutations and shared mutation helpers.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ADMIRAL, GENERAL, Request, RequestAdvice, RequestSettlement, RequestState, WorkspaceAuthority,
};
use formation_store::{GroupTx, RosterSeat};
use std::path::Path;
use time::OffsetDateTime;

use super::rule::{self, Failure};
use super::{Action, Change, Open};
use crate::app::grant;
use crate::app::mail::{Outcome as MailOutcome, SeatRef, send};
use crate::app::roster::catalog::GroupVersion;
use crate::app::wake;
use crate::composition::{Caller, HomeGroupContext};
use crate::runtime::{self, Ctx};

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

        let (workspace, binds) =
            rule::scope(self.actor, self.roster, input.workspace, &input.binds)?;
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
            let recipients =
                joined_group_settlement_recipients(self.tx, self.version, &request, self.roster)?;
            ("opened and settled", recipients)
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
        let id = runtime::reserve_envelope_id(self.tx, &self.actor.name, &mut sequence, "request")?;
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
            self.tx.messages().mark_request(receipt, &request.id)?;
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
    let bound = rule::bound_workspaces(&request.workspace, &request.binds);
    if bound.contains(&grant::ALL_WORKSPACES) {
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
            workspace: workspace.to_owned(),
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
    request.state = RequestState::Settled(Box::new(RequestSettlement {
        option,
        seat: actor.name.clone(),
        grant_id,
        limit,
        workspaces,
        note: checked_note(note)?,
        source: None,
        entered_by: None,
        terminal: false,
        reopened_by: None,
        reopened_terminal: false,
        reopened_at: None,
        at: now,
    }));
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

pub(super) fn run_group(
    ctx: &Ctx<'_>,
    home_group: &HomeGroupContext,
    change: Change,
    queue: &dyn Fn(&str) -> bool,
) -> Result<Request, Error> {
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

pub(super) fn joined_group_settlement_recipients(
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

pub(super) fn joined_group_caller(tx: &GroupTx<'_>, caller: &Caller) -> Result<String, Error> {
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
            if tx
                .seats()
                .get(name)?
                .is_some_and(|state| state.retired_at.is_some())
            {
                let refusal = runtime::retired_seat_refusal(name, tx.group_id());
                return Err(Failure::RetiredSeat(refusal).into());
            }
            if tx.seats().active_seen(name)?.is_none() {
                return Err(Failure::UnjoinedSeat(name.clone(), tx.group_id().to_string()).into());
            }
            Ok(name.clone())
        }
        Caller::None | Caller::Admiral => Err(Failure::SeatRequired.into()),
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

pub(super) fn checked_note(note: Option<String>) -> Result<Option<String>, Error> {
    note.as_deref()
        .map(|value| rule::text("note", value).map(str::to_owned))
        .transpose()
}
