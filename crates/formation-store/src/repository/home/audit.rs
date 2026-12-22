//! Group-scoped append-only audit log entries.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use crate::contract::{AuditEvent, GroupId};
use crate::error;
use crate::error::Failure;

/// Read-only audit log view for one group.
pub struct GroupAuditRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupAuditRead<'_> {
    /// First successful join recorded in this group, if any.
    pub fn first_join(&self) -> Result<Option<String>, Error> {
        if !self.available {
            return Ok(None);
        }
        first_join(self.conn, self.group_id)
    }

    /// All audit events recorded in this group in ascending per-group sequence order.
    pub fn list(&self) -> Result<Vec<(i64, AuditEvent)>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT seq, event FROM group_audit WHERE group_id = ?1 ORDER BY seq ASC")
            .map_err(error::sql)?;
        let rows = stmt
            .query_map([self.group_id.as_str()], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(error::sql)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error::sql)?;
        let mut events = Vec::with_capacity(rows.len());
        for (seq, raw) in rows {
            let event: AuditEvent = serde_json::from_str(&raw)
                .map_err(|err| Failure::HomeCorrupt(format!("invalid group_audit event: {err}")))?;
            events.push((seq, event));
        }
        Ok(events)
    }
}

/// Append-only audit writer scoped to one group.
pub struct GroupAudit<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupAudit<'_> {
    /// Persist one completed command outcome in this group and return its per-group sequence.
    pub fn append(&self, event: &AuditEvent) -> Result<i64, Error> {
        let encoded = serde_json::to_string(event).map_err(Failure::from)?;
        let seq = super::next_audit_seq(self.conn, self.group_id)?;
        self.conn
            .execute(
                "INSERT INTO group_audit (group_id, seq, event) VALUES (?1, ?2, ?3)",
                params![self.group_id.as_str(), seq, encoded],
            )
            .map_err(error::sql)?;
        Ok(seq)
    }
}

pub(super) fn first_join(conn: &Connection, group_id: &GroupId) -> Result<Option<String>, Error> {
    conn.query_row(
        "SELECT json_extract(event, '$.at') FROM group_audit
          WHERE group_id = ?1
            AND json_extract(event, '$.command') = 'mail join'
            AND json_extract(event, '$.status') = 'success'
          ORDER BY seq ASC LIMIT 1",
        [group_id.as_str()],
        |row| row.get(0),
    )
    .optional()
    .map_err(error::sql)
}
