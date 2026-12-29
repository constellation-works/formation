//! Owns the shared execution context, mailbox presence and the legacy-target
//! write refusal and may import composition, formation-store, cw-base, time,
//! tracing and serde.

mod audit;
mod envelope;
mod exec;
mod legacy;
mod occupant;
pub(crate) mod presence;
#[cfg(test)]
mod tests;

use crate::composition::{HomeGroupContext, HomeHookContext, HomeJoinContext, MailContext};

pub(crate) use audit::{AuditAction, AuditCaller, record_delivery, record_group_transaction};
pub(crate) use envelope::reserve_envelope_id;
pub(crate) use exec::{App, RoomAccess, exec};
pub(crate) use legacy::legacy_read_only;
pub(crate) use occupant::{holds_session, retired_seat_refusal};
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

/// Control characters (C0, DEL, C1), line and paragraph separators, and bidirectional
/// formatting marks.
pub(crate) fn hidden(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{2028}'
                | '\u{2029}'
                | '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
        )
}
