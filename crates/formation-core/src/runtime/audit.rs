//! Fail-open audit guard owned by the runtime.

use cw_base::Error;
use formation_store::contract::{AuditEvent, AuditInput, AuditStatus, GENERAL, HookProvider};
use formation_store::{GroupId, GroupTx, HomeStore};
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

/// The seat that ran a group transaction and whether it ran from the general's terminal.
pub(crate) struct AuditCaller<'a> {
    pub(crate) seat: &'a str,
    pub(crate) terminal: bool,
}

pub(super) struct AuditGuard<'a> {
    home: &'a HomeStore,
    group: &'a GroupId,
    event: AuditEvent,
    on_success: BTreeMap<String, AuditInput>,
    start: Instant,
}

impl<'a> AuditGuard<'a> {
    pub(super) fn new(
        home: &'a HomeStore,
        group: &'a GroupId,
        mut action: AuditAction,
        ctx: &Ctx<'_>,
    ) -> Self {
        let on_success = std::mem::take(&mut action.on_success);
        Self {
            home,
            group,
            event: event(ctx, action, (ctx.clock)()),
            on_success,
            start: Instant::now(),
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
}

impl Drop for AuditGuard<'_> {
    fn drop(&mut self) {
        self.event.duration_ms = duration_ms(self.start);
        let outcome = self.home.write(|tx| {
            let Ok(scoped) = tx.group(self.group) else {
                return Ok(());
            };
            let _ = scoped.audit().append(&self.event)?;
            Ok(())
        });
        if let Err(err) = outcome {
            tracing::warn!(error=%err, "could not record Formation audit event");
        }
    }
}

pub(crate) fn record_delivery(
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

/// Appends the success audit event for a command's group transaction. The event keeps the
/// command's own `now` and measures its duration from the command's `start`.
pub(crate) fn record_group_transaction(
    ctx: &Ctx<'_>,
    group: &GroupTx<'_>,
    action: AuditAction,
    caller: AuditCaller<'_>,
    target: &str,
    now: OffsetDateTime,
    start: Instant,
) -> Result<(), Error> {
    let AuditAction {
        command,
        mut inputs,
        on_success,
    } = action;
    inputs.extend(on_success);
    let event = AuditEvent {
        at: now,
        actor: ctx.actor.map(str::to_owned),
        caller: Some(caller.seat.to_owned()),
        terminal: caller.terminal,
        command: command.into(),
        inputs: Some(inputs),
        status: AuditStatus::Success,
        target: Some(target.to_owned()),
        error_code: None,
        duration_ms: duration_ms(start),
    };
    let _ = group.audit().append(&event)?;
    Ok(())
}

fn event(ctx: &Ctx<'_>, action: AuditAction, at: OffsetDateTime) -> AuditEvent {
    let operator = ctx
        .home_group
        .as_ref()
        .is_some_and(|group| matches!(group.caller, Caller::Admiral))
        .then(|| GENERAL.to_owned());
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
