//! Fail-open audit guard owned by the runtime.

use cw_base::Error;
use formation_store::contract::ADMIRAL;
use formation_store::contract::{AuditEvent, AuditInput, AuditStatus, HookProvider};
use formation_store::{Store, Tx};
use std::collections::BTreeMap;
use std::time::Instant;
use time::OffsetDateTime;

use super::Ctx;
use crate::composition::Caller;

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

pub(super) struct AuditGuard<'a> {
    store: &'a Store,
    event: AuditEvent,
    on_success: BTreeMap<String, AuditInput>,
    start: Instant,
    cancelled: bool,
}

impl<'a> AuditGuard<'a> {
    pub(super) fn new(store: &'a Store, mut action: AuditAction, ctx: &Ctx<'_>) -> Self {
        let on_success = std::mem::take(&mut action.on_success);
        Self {
            store,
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
        if let Err(err) = self.store.write(|tx| tx.audit().append(&self.event)) {
            tracing::warn!(error=%err,"could not record Formation audit event");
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
    tx.audit().append(&event)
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
    let admiral = ctx
        .mail
        .as_ref()
        .is_some_and(|mail| matches!(mail.caller, Caller::Admiral));
    AuditEvent {
        at,
        actor: ctx.actor.map(str::to_owned),
        caller: admiral.then(|| ADMIRAL.to_owned()),
        terminal: admiral,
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
