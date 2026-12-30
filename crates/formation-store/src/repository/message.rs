//! Message queries and row mapping.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, Row, ToSql, params};

use crate::contract::{
    DeliveryState, GroupId, LogMessage, Message, SentMessage, ThreadLink, rfc3339,
};
use crate::error;

pub(super) const INBOX_PAGE_SIZE: i64 = 32;

/// Constraints on a room history query.
pub struct LogQuery<'a> {
    /// Limit to mail involving this caller.
    pub caller: Option<&'a str>,
    /// Limit to mail involving this seat.
    pub seat: Option<&'a str>,
    /// Limit to mail involving this other seat.
    pub with: Option<&'a str>,
    /// Earliest storage time in Unix seconds.
    pub since: Option<i64>,
    /// Exclude watch mail.
    pub no_watch: bool,
    /// Maximum number of results.
    pub limit: i64,
    /// Select only these receipts.
    pub receipts: Option<&'a [i64]>,
}

/// Envelopes visible in a committed read.
pub struct Messages<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) has_sent_column: bool,
    pub(crate) has_delivered_column: bool,
    pub(crate) has_watch_mail: bool,
    pub(crate) has_terminal_mail: bool,
    pub(crate) has_request_mail: bool,
    pub(crate) has_reply_mail: bool,
}

impl Messages<'_> {
    /// Oldest pending messages for a recipient.
    pub fn unread(&self, seat: &str) -> Result<Vec<Message>, Error> {
        let (sent, delivered) = self.timestamp_columns();
        let watch = if self.has_watch_mail {
            "watch_name, watch_added_by"
        } else {
            "NULL, NULL"
        };
        let terminal = if self.has_terminal_mail {
            "terminal"
        } else {
            "0"
        };
        let (reply, request) = self.link_columns();
        let mut statement = self
            .conn
            .prepare(&format!(
                "SELECT receipt, id, sender, body, {sent}, {delivered}, {watch}, {terminal},
                        {reply}, {request}
                   FROM messages
                  WHERE recipient = ?1 AND ack = 0
                  ORDER BY receipt
                  LIMIT ?2"
            ))
            .map_err(error::sql)?;

        statement
            .query_map(params![seat, INBOX_PAGE_SIZE], envelope)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    /// Newest sends by this seat, with the total before limiting.
    pub fn sent(&self, seat: &str, limit: i64) -> Result<(i64, Vec<SentMessage>), Error> {
        let (sent, delivered) = self.timestamp_columns();
        let total = self
            .conn
            .query_row(
                "SELECT count(*) FROM messages WHERE sender = ?",
                [seat],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        let mut statement = self
            .conn
            .prepare(&format!(
                "SELECT receipt, id, recipient, {sent}, ack, {delivered} IS NOT NULL
                   FROM messages WHERE sender = ? ORDER BY receipt DESC LIMIT ?"
            ))
            .map_err(error::sql)?;
        let messages = statement
            .query_map(params![seat, limit], sent_message)
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)?;
        Ok((total, messages))
    }

    /// Read matching room history, constrained before applying the limit.
    pub fn log(&self, query: &LogQuery<'_>) -> Result<Vec<LogMessage>, Error> {
        self.log_matching(query, |_| true)
    }

    /// Visit matching receipts in newest-first order and load only the selected envelopes.
    pub fn log_matching(
        &self,
        query: &LogQuery<'_>,
        include: impl FnMut(i64) -> bool,
    ) -> Result<Vec<LogMessage>, Error> {
        let (sent, delivered) = self.timestamp_columns();
        let (watch_name, watch_added_by) = if self.has_watch_mail {
            ("watch_name", "watch_added_by")
        } else {
            ("NULL", "NULL")
        };
        let terminal = if self.has_terminal_mail {
            "terminal"
        } else {
            "0"
        };
        let (reply_to, request_id) = self.link_columns();
        let columns = LogColumns {
            sent,
            delivered,
            watch_name,
            watch_added_by,
            terminal,
            reply_to,
            request_id,
        };
        select_log(self.conn, None, &columns, query, include)
    }

    /// Explicit links in receipt order, including links through envelopes omitted by a log filter.
    pub fn thread_links(&self) -> Result<Vec<ThreadLink>, Error> {
        let (reply, request) = self.link_columns();
        let mut statement = self
            .conn
            .prepare(&format!(
                "SELECT receipt, {reply}, {request} FROM messages
              WHERE {reply} IS NOT NULL OR {request} IS NOT NULL ORDER BY receipt"
            ))
            .map_err(error::sql)?;
        statement
            .query_map([], |row| {
                Ok(ThreadLink {
                    receipt: row.get(0)?,
                    reply_to: row.get(1)?,
                    request_id: row.get(2)?,
                })
            })
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)
    }

    fn link_columns(&self) -> (&'static str, &'static str) {
        let reply = if self.has_reply_mail {
            "reply_to"
        } else {
            "NULL"
        };
        let request = if self.has_request_mail {
            "request_id"
        } else {
            "NULL"
        };
        (reply, request)
    }

    fn timestamp_columns(&self) -> (&'static str, &'static str) {
        let sent = if self.has_sent_column { "sent" } else { "NULL" };
        let delivered = if self.has_delivered_column {
            "delivered"
        } else {
            "NULL"
        };
        (sent, delivered)
    }
}

/// SQL expressions a log reads from its envelope table, with fallbacks for absent columns.
pub(super) struct LogColumns {
    pub(super) sent: &'static str,
    pub(super) delivered: &'static str,
    pub(super) watch_name: &'static str,
    pub(super) watch_added_by: &'static str,
    pub(super) terminal: &'static str,
    pub(super) reply_to: &'static str,
    pub(super) request_id: &'static str,
}

/// Original values needed to distinguish a retry from a conflicting send.
pub struct PriorDelivery {
    /// Stable receipt assigned to the original send.
    pub receipt: i64,
    /// Addressed seat.
    pub recipient: String,
    /// Payload that must match on replay.
    pub body: String,
    /// Answered receipt that must match on replay.
    pub reply_to: Option<i64>,
}

pub(super) fn sent_message(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<SentMessage> {
    let state = match (row.get(4)?, row.get(5)?) {
        (true, _) => DeliveryState::Acked,
        (false, true) => DeliveryState::Delivered,
        (false, false) => DeliveryState::Stored,
    };
    Ok(SentMessage {
        receipt: row.get(0)?,
        id: row.get(1)?,
        recipient: row.get(2)?,
        sent: row.get::<_, Option<i64>>(3)?.and_then(rfc3339),
        state,
    })
}

pub(super) fn envelope(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<Message> {
    Ok(Message {
        receipt: row.get(0)?,
        id: row.get(1)?,
        sender: row.get(2)?,
        body: row.get(3)?,
        watch_name: row.get(6)?,
        watch_added_by: row.get(7)?,
        terminal: row.get(8)?,
        reply_to: row.get(9)?,
        request_id: row.get(10)?,
        sent: row.get::<_, Option<i64>>(4)?.and_then(rfc3339),
        delivered: row.get::<_, Option<i64>>(5)?.and_then(rfc3339),
    })
}

/// Select newest-first envelopes from one group, or from the room when `group_id` is `None`.
///
/// The limit applies before `include`, which sees each selected receipt once. Only accepted rows
/// are decoded.
pub(super) fn select_log(
    conn: &Connection,
    group_id: Option<&GroupId>,
    columns: &LogColumns,
    query: &LogQuery<'_>,
    mut include: impl FnMut(i64) -> bool,
) -> Result<Vec<LogMessage>, Error> {
    let LogColumns {
        sent,
        delivered,
        watch_name,
        watch_added_by,
        terminal,
        reply_to,
        request_id,
    } = columns;
    let group_id = group_id.map(GroupId::as_str);
    let (table, group_filter) = if group_id.is_some() {
        ("group_message", "AND group_id = ?8")
    } else {
        ("messages", "")
    };
    let receipts = query
        .receipts
        .map(|receipts| serde_json::json!(receipts).to_string());
    let receipt_filter = if receipts.is_some() {
        "AND receipt IN (SELECT value FROM json_each(?6))"
    } else {
        ""
    };
    let sql = format!(
        "SELECT receipt, id, sender, recipient, body, {sent}, ack, {delivered},
                {watch_name}, {watch_added_by}, {terminal}, {reply_to}, {request_id}
           FROM {table}
          WHERE (?1 IS NULL OR sender = ?1 OR recipient = ?1)
            AND (?2 IS NULL OR sender = ?2 OR recipient = ?2)
            AND (?3 IS NULL OR sender = ?3 OR recipient = ?3)
            AND (?4 IS NULL OR {sent} >= ?4)
            AND (?5 = 0 OR {watch_name} IS NULL)
            {receipt_filter}
            {group_filter}
          ORDER BY receipt DESC
          LIMIT ?7"
    );
    let mut values: Vec<&dyn ToSql> = vec![
        &query.caller,
        &query.seat,
        &query.with,
        &query.since,
        &query.no_watch,
        &receipts,
        &query.limit,
    ];
    if let Some(group_id) = &group_id {
        values.push(group_id);
    }
    let mut statement = conn.prepare(&sql).map_err(error::sql)?;
    let mut rows = statement.query(values.as_slice()).map_err(error::sql)?;
    let mut messages = Vec::new();
    while let Some(row) = rows.next().map_err(error::sql)? {
        if include(row.get(0).map_err(error::sql)?) {
            messages.push(log_message(row).map_err(error::sql)?);
        }
    }
    Ok(messages)
}

fn log_message(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<LogMessage> {
    let ack: bool = row.get(6)?;
    let delivered: Option<i64> = row.get(7)?;
    Ok(LogMessage {
        receipt: row.get(0)?,
        id: row.get(1)?,
        sender: row.get(2)?,
        recipient: row.get(3)?,
        body: row.get(4)?,
        sent: row.get::<_, Option<i64>>(5)?.and_then(rfc3339),
        state: if ack {
            DeliveryState::Acked
        } else if delivered.is_some() {
            DeliveryState::Delivered
        } else {
            DeliveryState::Stored
        },
        watch_name: row.get(8)?,
        watch_added_by: row.get(9)?,
        terminal: row.get(10)?,
        reply_to: row.get(11)?,
        request_id: row.get(12)?,
        delivered: delivered.and_then(rfc3339),
    })
}
