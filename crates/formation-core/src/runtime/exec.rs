//! Every app enters through the same composition, dispatch and audit boundary.

use cw_base::Error;

use super::Ctx;
use super::audit::{AuditAction, AuditGuard};
use crate::composition::{Caller, HookContext, JoinContext, TargetContext};
use crate::{Env, composition};

/// Group/room target access required by an app command.
///
/// Contextual variants (`Join`, `Member`, `OptionalSeat`, `OptionalMember`) resolve the target
/// centrally through `composition`: explicit CLI/env selector first, then a verified joined
/// session, then a unique active group for a terminal without an agent session or non-admiral
/// `--as`. Conflicting selectors and ambiguous targets refuse before any store is opened.
pub(crate) enum RoomAccess<'a> {
    None,
    Join(&'a str),
    /// An existing group/room whose caller must be resolved (or the terminal admiral).
    Member,
    /// An existing group/room whose caller is optional and not treated as admiral.
    OptionalSeat,
    /// An existing group/room whose caller is optional and may be the terminal admiral.
    OptionalMember,
    Hook(&'a str),
}

pub(crate) trait App {
    type Command;

    type Outcome;

    fn preflight(_: &Self::Command) -> Result<(), Error> {
        Ok(())
    }

    fn room_access(cmd: &Self::Command) -> RoomAccess<'_>;

    fn audit(cmd: &Self::Command) -> Option<AuditAction>;

    /// The audit action of a command the admiral calls. An app that admits the admiral also lists
    /// here the commands that write for every caller but audit no seat's call.
    fn admiral_audit(cmd: &Self::Command) -> Option<AuditAction> {
        Self::audit(cmd)
    }

    fn run(ctx: &Ctx<'_>, cmd: Self::Command) -> Result<Self::Outcome, Error>;

    fn target(_: &Self::Outcome) -> Option<String> {
        None
    }
}

pub(crate) fn exec<A: App, R>(
    env: &Env,
    cmd: A::Command,
    finish: impl FnOnce(Result<A::Outcome, Error>) -> R,
) -> R {
    if let Err(error) = A::preflight(&cmd) {
        return finish(Err(error));
    }
    let mut mail = None;
    let mut home_group = None;
    let mut home_join = None;
    let mut home_hook = None;
    let resolved = match A::room_access(&cmd) {
        RoomAccess::None => Ok(()),
        RoomAccess::Join(seat) => composition::compose_join(env, seat).map(|joined| match joined {
            JoinContext::Legacy(context) => mail = Some(context),
            JoinContext::Home(context) => home_join = Some(context),
        }),
        RoomAccess::Member => composition::compose_existing(env, true).map(|target| match target {
            TargetContext::Legacy(context) => mail = Some(context),
            TargetContext::Home(context) => home_group = Some(context),
        }),
        RoomAccess::OptionalSeat => {
            composition::compose_optional_seat(env).map(|target| match target {
                TargetContext::Legacy(context) => mail = Some(context),
                TargetContext::Home(context) => home_group = Some(context),
            })
        }
        RoomAccess::OptionalMember => {
            composition::compose_optional_member(env).map(|target| match target {
                TargetContext::Legacy(context) => mail = Some(context),
                TargetContext::Home(context) => home_group = Some(context),
            })
        }
        RoomAccess::Hook(session) => {
            composition::compose_hook(env, session).map(|hook| match hook {
                Some(HookContext::Legacy(context)) => mail = Some(context),
                Some(HookContext::Home(context)) => home_hook = Some(context),
                None => {}
            })
        }
    };
    if let Err(error) = resolved {
        return finish(Err(error));
    }
    let ctx = Ctx {
        env,
        mail,
        home_group,
        home_join,
        home_hook,
        actor: env.actor.as_deref(),
        cwd: env.cwd.as_deref(),
        clock: time::OffsetDateTime::now_utc,
        audit_write: std::cell::Cell::new(true),
    };
    let mut guard = if let Some(mail) = ctx.mail.as_ref() {
        let action = if matches!(mail.caller, Caller::Admiral) {
            A::admiral_audit(&cmd)
        } else {
            A::audit(&cmd)
        };
        action.map(|action| AuditGuard::new(&mail.store, action, &ctx))
    } else if let Some(group) = ctx.home_group.as_ref() {
        let action = if matches!(group.caller, Caller::Admiral) {
            A::admiral_audit(&cmd)
        } else {
            A::audit(&cmd)
        };
        action.map(|action| AuditGuard::new_home(&group.home, &group.group, action, &ctx))
    } else if let Some(joined) = ctx.home_join.as_ref() {
        A::audit(&cmd).map(|action| AuditGuard::new_home(&joined.home, &joined.group, action, &ctx))
    } else {
        None
    };
    let result = A::run(&ctx, cmd);
    if let Some(guard) = &mut guard {
        if ctx.audit_write.get() {
            guard.record(result.as_ref().map(A::target).map_err(Error::code));
        } else {
            guard.cancel();
        }
    }
    finish(result)
}
