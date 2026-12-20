//! Every app enters through the same composition, dispatch and audit boundary.

use cw_base::Error;

use super::Ctx;
use super::audit::{AuditAction, AuditGuard};
use crate::composition::Caller;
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
    let mail = match A::room_access(&cmd) {
        RoomAccess::None => Ok(None),
        RoomAccess::Join(seat) => composition::compose_join(env, seat).map(Some),
        RoomAccess::Member => composition::compose_existing(env, true).map(Some),
        RoomAccess::OptionalSeat => composition::compose_optional_seat(env).map(Some),
        RoomAccess::OptionalMember => composition::compose_optional_member(env).map(Some),
        RoomAccess::Hook(session) => composition::compose_hook(env, session),
    };
    let mail = match mail {
        Ok(mail) => mail,
        Err(error) => return finish(Err(error)),
    };
    let ctx = Ctx {
        env,
        mail,
        actor: env.actor.as_deref(),
        cwd: env.cwd.as_deref(),
        clock: time::OffsetDateTime::now_utc,
        audit_write: std::cell::Cell::new(true),
    };
    let mut guard = ctx.mail.as_ref().and_then(|mail| {
        let action = if matches!(mail.caller, Caller::Admiral) {
            A::admiral_audit(&cmd)
        } else {
            A::audit(&cmd)
        };
        action.map(|action| AuditGuard::new(&mail.store, action, &ctx))
    });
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
