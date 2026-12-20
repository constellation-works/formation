//! Best-effort wake after committing new mail.

use cw_base::Error;
use formation_store::SessionId;
use formation_store::contract::HookProvider;

use crate::composition::{has_conflicting_legacy_hook_route, is_hook_room};
use crate::runtime::{Ctx, Target};

pub(super) fn after_commit(ctx: &Ctx<'_>, recipient: &str, queue: &dyn Fn(&str) -> bool) {
    match claim(ctx, recipient) {
        Ok(Some(session)) => {
            // A failed call may already have reached the local queue. Keep
            // the claim until lifecycle activity starts a new idle period.
            if !queue(session.as_str()) {
                tracing::warn!("Codex queue wake failed; mail remains available to the hook");
            }
        }
        Ok(None) => {}
        Err(error) => tracing::warn!(
            code = error.code(),
            "could not check Codex wake eligibility"
        ),
    }
}

fn claim(ctx: &Ctx<'_>, recipient: &str) -> Result<Option<SessionId>, Error> {
    match ctx.target()? {
        Target::Legacy(mail) => {
            let Some(session) = mail.store.read()?.seats().idle_codex(recipient)? else {
                return Ok(None);
            };

            // A session may have moved to another room without clearing this room's seat.
            let claimed = mail.store.write(|tx| {
                Ok(tx.messages().count_undelivered(recipient)? > 0
                    && is_hook_room(ctx.env, &mail.room, &session)?
                    && tx.seats().claim_codex_wake(recipient, &session)?)
            })?;
            Ok(claimed.then_some(session))
        }
        Target::Home(home_group) => {
            let snapshot = home_group.home.read()?;
            let Some(seat) = snapshot.group(&home_group.group)?.seats().get(recipient)? else {
                return Ok(None);
            };
            if seat.retired_at.is_some()
                || seat.hook_provider != Some(HookProvider::Codex)
                || seat.hook_busy != Some(false)
                || seat.wake_requested
            {
                return Ok(None);
            }
            let Some(session) = seat.session_id else {
                return Ok(None);
            };
            let generation = seat.generation;
            drop(snapshot);

            let claimed = home_group.home.write_group(&home_group.group, |tx| {
                Ok(tx.messages().count_undelivered(recipient)? > 0
                    && !has_conflicting_legacy_hook_route(ctx.env, &session)?
                    && tx
                        .seats()
                        .verify_session_route(recipient, generation, &session)?
                    && tx
                        .seats()
                        .claim_codex_wake_for_generation(recipient, generation, &session)?)
            })?;
            Ok(claimed.then_some(session))
        }
    }
}
