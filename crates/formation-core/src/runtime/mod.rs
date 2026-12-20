//! Owns the shared execution context for offline and room commands and may import
//! composition, formation-store, cw-base, time and tracing.

mod audit;
mod envelope;
mod exec;
mod presence;
#[cfg(test)]
mod tests;

use crate::composition::{HomeHookContext, HomeJoinContext, MailContext};

pub(crate) use audit::{AuditAction, record_delivery, record_group_delivery, record_transaction};
pub(crate) use envelope::reserve_envelope_id;
pub(crate) use exec::{App, RoomAccess, exec};
pub(crate) use presence::held;

pub(crate) struct Ctx<'a> {
    pub(crate) env: &'a crate::Env,
    pub(crate) mail: Option<MailContext>,
    pub(crate) home_join: Option<HomeJoinContext>,
    pub(crate) home_hook: Option<HomeHookContext>,
    pub(crate) actor: Option<&'a str>,
    pub(crate) cwd: Option<&'a std::path::Path>,
    pub(crate) clock: fn() -> time::OffsetDateTime,
    pub(crate) audit_write: std::cell::Cell<bool>,
}

impl Ctx<'_> {
    pub(crate) fn mail(&self) -> Result<&MailContext, cw_base::Error> {
        self.mail.as_ref().ok_or_else(|| {
            cw_base::Error::new(
                cw_base::Kind::Internal,
                "missing_context",
                std::io::Error::other("mail context unavailable"),
            )
        })
    }
}
