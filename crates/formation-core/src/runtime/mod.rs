//! Owns the shared execution context for offline and room commands and may import
//! composition, formation-store, cw-base, time and tracing.

mod audit;
mod envelope;
mod exec;
mod presence;
#[cfg(test)]
mod tests;

use crate::composition::{HomeGroupContext, HomeHookContext, HomeJoinContext, MailContext};

pub(crate) use audit::{
    AuditAction, ROSTER_CLOSE, record_delivery, record_group_delivery, record_transaction,
};
pub(crate) use envelope::{reserve_envelope_id, reserve_group_envelope_id};
pub(crate) use exec::{App, RoomAccess, exec};
pub(crate) use presence::held;

/// Resolved legacy room or versioned per-home group target for a contextual command.
pub(crate) enum Target<'a> {
    Legacy(&'a MailContext),
    Home(&'a HomeGroupContext),
}

pub(crate) struct Ctx<'a> {
    pub(crate) env: &'a crate::Env,
    pub(crate) mail: Option<MailContext>,
    pub(crate) home_group: Option<HomeGroupContext>,
    pub(crate) home_join: Option<HomeJoinContext>,
    pub(crate) home_hook: Option<HomeHookContext>,
    pub(crate) actor: Option<&'a str>,
    pub(crate) cwd: Option<&'a std::path::Path>,
    pub(crate) clock: fn() -> time::OffsetDateTime,
    pub(crate) audit_write: std::cell::Cell<bool>,
}

impl Ctx<'_> {
    pub(crate) fn target(&self) -> Result<Target<'_>, cw_base::Error> {
        if let Some(home) = self.home_group.as_ref() {
            return Ok(Target::Home(home));
        }
        self.mail().map(Target::Legacy)
    }

    pub(crate) fn mail(&self) -> Result<&MailContext, cw_base::Error> {
        if let Some(mail) = self.mail.as_ref() {
            return Ok(mail);
        }
        // A versioned home-group target has no legacy mail context. Commands
        // not yet migrated to `target()` call `mail()`; refuse them clearly
        // instead of reporting an internal missing-context error.
        if let Some(home) = self.home_group.as_ref() {
            return Err(cw_base::Error::new(
                cw_base::Kind::Refused,
                "group_not_supported",
                std::io::Error::other(format!(
                    "this command does not yet support versioned home group `{}` \
                     in formation.sqlite3",
                    home.group,
                )),
            ));
        }
        Err(cw_base::Error::new(
            cw_base::Kind::Internal,
            "missing_context",
            std::io::Error::other("mail context unavailable"),
        ))
    }
}
