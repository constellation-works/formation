//! Best-effort wake after committing new mail.

use cw_base::Error;
use formation_store::SessionId;
use formation_store::contract::HookProvider;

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
    let (home, group) = if let Some(hook) = &ctx.home_hook {
        (&hook.home, &hook.group)
    } else {
        match ctx.target()? {
            // A legacy room takes no mail.
            Target::Legacy(_) => return Ok(None),
            Target::Home(home_group) => (&home_group.home, &home_group.group),
        }
    };
    let snapshot = home.read()?;
    let Some(seat) = snapshot.group(group)?.seats().get(recipient)? else {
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

    let claimed = home.write_group(group, |tx| {
        Ok(tx.messages().count_undelivered(recipient)? > 0
            && tx
                .seats()
                .verify_session_route(recipient, generation, &session)?
            && tx
                .seats()
                .claim_codex_wake_for_generation(recipient, generation, &session)?)
    })?;
    Ok(claimed.then_some(session))
}
