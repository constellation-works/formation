//! Fail-open audit guard owned by the runtime.

use cw_base::Error;
use formation_store::contract::{
    ADMIRAL, AuditEvent, AuditInput, AuditStatus, GENERAL, HookProvider,
};
use formation_store::{GroupId, GroupTx, HomeStore, Store, Tx};
use std::collections::BTreeMap;
use std::time::Instant;
use time::OffsetDateTime;

use super::Ctx;
use crate::composition::Caller;

/// The one command whose own event is written to the room it closed.
pub(crate) const ROSTER_CLOSE: &str = "roster close";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AuditAction {
    command: &'static str,
    inputs: BTreeMap<String, AuditInput>,
    on_success: BTreeMap<String, AuditInput>,
}

impl AuditAction {
    pub(crate) fn new<const N: usize>(
        command: &'static str,
        inputs: [(&'static str, AuditInput); N],
    ) -> Self {
        Self {
            command,
            inputs: BTreeMap::from_iter(inputs.map(|(name, value)| (name.to_owned(), value))),
            on_success: BTreeMap::new(),
        }
    }

    /// Replace a recorded input once the command succeeds, for a value the command itself
    /// confirmed. A failed command keeps the evidence it started with.
    #[must_use]
    pub(crate) fn confirmed_on_success(mut self, name: &'static str, value: AuditInput) -> Self {
        self.on_success.insert(name.to_owned(), value);
        self
    }
}

enum AuditSink<'a> {
    Room(&'a Store),
    Home {
        home: &'a HomeStore,
        group: &'a GroupId,
    },
}

pub(super) struct AuditGuard<'a> {
    sink: AuditSink<'a>,
    event: AuditEvent,
    on_success: BTreeMap<String, AuditInput>,
    start: Instant,
    cancelled: bool,
}

impl<'a> AuditGuard<'a> {
    pub(super) fn new(store: &'a Store, mut action: AuditAction, ctx: &Ctx<'_>) -> Self {
        let on_success = std::mem::take(&mut action.on_success);
        Self {
            sink: AuditSink::Room(store),
            event: event(ctx, action, (ctx.clock)()),
            on_success,
            start: Instant::now(),
            cancelled: false,
        }
    }

    pub(super) fn new_home(
        home: &'a HomeStore,
        group: &'a GroupId,
        mut action: AuditAction,
        ctx: &Ctx<'_>,
    ) -> Self {
        let on_success = std::mem::take(&mut action.on_success);
        Self {
            sink: AuditSink::Home { home, group },
            event: event(ctx, action, (ctx.clock)()),
            on_success,
            start: Instant::now(),
            cancelled: false,
        }
    }

    pub(super) fn record(&mut self, result: Result<Option<String>, &str>) {
        match result {
            Ok(target) => {
                self.event.status = AuditStatus::Success;
                self.event.target = target;
                if let Some(inputs) = &mut self.event.inputs {
                    inputs.append(&mut self.on_success);
                }
            }
            Err(code) => self.event.error_code = Some(code.into()),
        }
    }

    pub(super) fn cancel(&mut self) {
        self.cancelled = true;
    }
}

impl Drop for AuditGuard<'_> {
    fn drop(&mut self) {
        if self.cancelled {
            return;
        }
        self.event.duration_ms = duration_ms(self.start);
        let outcome = match self.sink {
            // Only the event of `roster close` itself follows the closure it records.
            AuditSink::Room(store)
                if self.event.status == AuditStatus::Success
                    && self.event.command == ROSTER_CLOSE =>
            {
                store.write_closing(|tx| tx.audit().append(&self.event))
            }
            // A closed room takes no writes, so its refusals leave no event either: neither
            // one refused with `room_closed`, nor one refused earlier for another reason.
            AuditSink::Room(store)
                if self.event.error_code.as_deref() == Some("room_closed")
                    || matches!(store.is_closed(), Ok(true)) =>
            {
                return;
            }
            AuditSink::Room(store) => store.write(|tx| tx.audit().append(&self.event)),
            AuditSink::Home { home, group } => home.write(|tx| {
                let Ok(scoped) = tx.group(group) else {
                    return Ok(());
                };
                let _ = scoped.audit().append(&self.event)?;
                Ok(())
            }),
        };
        // A room that closed after the check above refuses the same way; that is no warning.
        if let Err(err) = outcome
            && err.code() != "room_closed"
        {
            tracing::warn!(error=%err, "could not record Formation audit event");
        }
    }
}

pub(crate) fn record_delivery(
    ctx: &Ctx<'_>,
    tx: &Tx<'_>,
    receipt: i64,
    provider: HookProvider,
    at: OffsetDateTime,
    start: Instant,
) -> Result<(), Error> {
    let event = delivery_event(ctx, receipt, provider, at, start);
    tx.audit().append(&event)
}

pub(crate) fn record_group_delivery(
    ctx: &Ctx<'_>,
    group: &GroupTx<'_>,
    receipt: i64,
    provider: HookProvider,
    at: OffsetDateTime,
    start: Instant,
) -> Result<(), Error> {
    let event = delivery_event(ctx, receipt, provider, at, start);
    let _ = group.audit().append(&event)?;
    Ok(())
}

fn delivery_event(
    ctx: &Ctx<'_>,
    receipt: i64,
    provider: HookProvider,
    at: OffsetDateTime,
    start: Instant,
) -> AuditEvent {
    let action = AuditAction::new(
        "hook delivery",
        [
            ("receipt", AuditInput::Integer(receipt)),
            ("provider", AuditInput::Provider(provider)),
            ("recipient", AuditInput::Redacted),
            ("session_id", AuditInput::Redacted),
            ("body", AuditInput::Redacted),
        ],
    );
    let mut event = event(ctx, action, at);
    event.status = AuditStatus::Success;
    event.target = Some(receipt.to_string());
    event.duration_ms = duration_ms(start);
    event
}

/// Record a completed operation in the same transaction as its effects.
pub(crate) fn record_transaction(
    ctx: &Ctx<'_>,
    tx: &Tx<'_>,
    action: AuditAction,
    caller: &str,
    target: &str,
    at: OffsetDateTime,
    start: Instant,
) -> Result<(), Error> {
    let mut event = event(ctx, action, at);
    event.caller = Some(caller.to_owned());
    event.status = AuditStatus::Success;
    event.target = Some(target.to_owned());
    event.duration_ms = duration_ms(start);
    tx.audit().append(&event)
}

fn event(ctx: &Ctx<'_>, action: AuditAction, at: OffsetDateTime) -> AuditEvent {
    let operator = if ctx
        .home_group
        .as_ref()
        .is_some_and(|group| matches!(group.caller, Caller::Admiral))
    {
        Some(GENERAL.to_owned())
    } else if ctx
        .mail
        .as_ref()
        .is_some_and(|mail| matches!(mail.caller, Caller::Admiral))
    {
        Some(ADMIRAL.to_owned())
    } else {
        None
    };
    let terminal = operator.is_some();
    AuditEvent {
        at,
        actor: ctx.actor.map(str::to_owned),
        caller: operator,
        terminal,
        command: action.command.into(),
        inputs: Some(action.inputs),
        status: AuditStatus::Failure,
        target: None,
        error_code: None,
        duration_ms: 0,
    }
}

fn duration_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
