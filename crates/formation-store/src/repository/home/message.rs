//! Group-scoped mail envelopes, per-group monotonic receipts and thread links.

use cw_base::Error;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, params};

use super::seat;
use crate::contract::{
    GENERAL, GroupId, LogMessage, Mailbox, Message, SentMessage, ThreadLink, Undelivered,
};
use crate::error;
use crate::error::Failure;
use crate::repository::message::{
    INBOX_PAGE_SIZE, LogQuery, PriorDelivery, envelope, log_message, sent_message,
};

/// Envelopes visible in one group's committed snapshot.
pub struct GroupMessages<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupMessages<'_> {
    /// Oldest pending messages for a recipient in this group.
    pub fn unread(&self, seat_name: &str) -> Result<Vec<Message>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT receipt, id, sender, body, sent, delivered, watch_name, watch_added_by,
                        terminal, reply_to, request_id
                   FROM group_message
                  WHERE group_id = ?1 AND recipient = ?2 AND ack = 0
                  ORDER BY receipt ASC
                  LIMIT ?3",
            )
            .map_err(error::sql)?;
        stmt.query_map(
            params![self.group_id.as_str(), seat_name, INBOX_PAGE_SIZE],
            envelope,
        )
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }

    /// Whether a recipient in this group has mail eligible for hook delivery.
    pub fn has_undelivered(&self, seat_name: &str) -> Result<bool, Error> {
        if !self.available {
            return Ok(false);
        }
        self.conn
            .query_row(
                "SELECT EXISTS (
                    SELECT 1 FROM group_message
                     WHERE group_id = ?1 AND recipient = ?2
                       AND ack = 0 AND delivered IS NULL
                 )",
                params![self.group_id.as_str(), seat_name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Newest sends by `seat_name` in this group, with the group-scoped total before limiting.
    pub fn sent(&self, seat_name: &str, limit: i64) -> Result<(i64, Vec<SentMessage>), Error> {
        if !self.available {
            return Ok((0, Vec::new()));
        }
        let total = self
            .conn
            .query_row(
                "SELECT count(*) FROM group_message WHERE group_id = ?1 AND sender = ?2",
                params![self.group_id.as_str(), seat_name],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT receipt, id, recipient, sent, ack, delivered IS NOT NULL
                   FROM group_message
                  WHERE group_id = ?1 AND sender = ?2
                  ORDER BY receipt DESC
                  LIMIT ?3",
            )
            .map_err(error::sql)?;
        let messages = stmt
            .query_map(
                params![self.group_id.as_str(), seat_name, limit],
                sent_message,
            )
            .map_err(error::sql)?
            .collect::<Result<_, _>>()
            .map_err(error::sql)?;
        Ok((total, messages))
    }

    /// Read matching mail history strictly within this group.
    pub fn log(&self, query: &LogQuery<'_>) -> Result<Vec<LogMessage>, Error> {
        self.log_matching(query, |_| true)
    }

    /// Visit matching receipts in this group in newest-first order and load selected envelopes.
    pub fn log_matching(
        &self,
        query: &LogQuery<'_>,
        mut include: impl FnMut(i64) -> bool,
    ) -> Result<Vec<LogMessage>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let receipts = query
            .receipts
            .map(|items| serde_json::json!(items).to_string());
        let receipt_filter = if receipts.is_some() {
            "AND receipt IN (SELECT value FROM json_each(?7))"
        } else {
            ""
        };
        let sql = format!(
            "SELECT receipt, id, sender, recipient, body, sent, ack,
                    delivered, watch_name, watch_added_by, terminal, reply_to, request_id
               FROM group_message
              WHERE group_id = ?1
                AND (?2 IS NULL OR sender = ?2 OR recipient = ?2)
                AND (?3 IS NULL OR sender = ?3 OR recipient = ?3)
                AND (?4 IS NULL OR sender = ?4 OR recipient = ?4)
                AND (?5 IS NULL OR sent >= ?5)
                AND (?6 = 0 OR watch_name IS NULL)
                {receipt_filter}
              ORDER BY receipt DESC
              LIMIT ?8"
        );
        let mut stmt = self.conn.prepare(&sql).map_err(error::sql)?;
        let mut rows = stmt
            .query(params![
                self.group_id.as_str(),
                query.caller,
                query.seat,
                query.with,
                query.since,
                query.no_watch,
                receipts,
                query.limit,
            ])
            .map_err(error::sql)?;
        let mut messages = Vec::new();
        while let Some(row) = rows.next().map_err(error::sql)? {
            if include(row.get(0).map_err(error::sql)?) {
                messages.push(log_message(row).map_err(error::sql)?);
            }
        }
        Ok(messages)
    }

    /// Mailbox counts for an implicit operator identity (such as `general`) strictly within this
    /// group.
    pub fn operator_mailbox(&self, name: &str) -> Result<Mailbox, Error> {
        if !self.available {
            return Ok(Mailbox {
                name: name.to_owned(),
                undelivered: 0,
                unacknowledged: 0,
                seen: 0,
            });
        }
        operator_mailbox(self.conn, self.group_id, name)
    }

    /// Explicit thread links in receipt order strictly within this group.
    pub fn thread_links(&self) -> Result<Vec<ThreadLink>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT receipt, reply_to, request_id
                   FROM group_message
                  WHERE group_id = ?1
                    AND (reply_to IS NOT NULL OR request_id IS NOT NULL)
                  ORDER BY receipt ASC",
            )
            .map_err(error::sql)?;
        stmt.query_map([self.group_id.as_str()], |row| {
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
}

/// Group-scoped mail mutations inside one write transaction.
pub struct GroupMessagesMut<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
}

impl GroupMessagesMut<'_> {
    /// Count mail eligible for hook delivery in this group.
    pub fn count_undelivered(&self, seat_name: &str) -> Result<i64, Error> {
        self.conn
            .query_row(
                "SELECT count(*) FROM group_message
                  WHERE group_id = ?1 AND recipient = ?2
                    AND ack = 0 AND delivered IS NULL",
                params![self.group_id.as_str(), seat_name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// When the oldest mail eligible for hook delivery in this group was sent.
    pub fn oldest_undelivered_sent(&self, seat_name: &str) -> Result<Option<i64>, Error> {
        self.conn
            .query_row(
                "SELECT min(sent) FROM group_message
                  WHERE group_id = ?1 AND recipient = ?2
                    AND ack = 0 AND delivered IS NULL",
                params![self.group_id.as_str(), seat_name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Visit eligible mail in this group in receipt order until the visitor returns false.
    pub fn visit_undelivered(
        &self,
        seat_name: &str,
        mut visit: impl FnMut(Message) -> bool,
    ) -> Result<(), Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT receipt, id, sender, body, sent, delivered, watch_name, watch_added_by,
                        terminal, reply_to, request_id
                   FROM group_message
                  WHERE group_id = ?1 AND recipient = ?2
                    AND ack = 0 AND delivered IS NULL
                  ORDER BY receipt ASC",
            )
            .map_err(error::sql)?;
        for message in stmt
            .query_map(params![self.group_id.as_str(), seat_name], envelope)
            .map_err(error::sql)?
        {
            if !visit(message.map_err(error::sql)?) {
                break;
            }
        }
        Ok(())
    }

    /// Record the hook delivery of `receipt` strictly within this group.
    pub fn deliver(&self, receipt: i64, now: i64) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_message SET delivered = ?3
                  WHERE group_id = ?1 AND receipt = ?2",
                params![self.group_id.as_str(), receipt, now],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Look up the original send by `(sender, id)` strictly within this group.
    pub fn prior_delivery(&self, sender: &str, id: &str) -> Result<Option<PriorDelivery>, Error> {
        self.conn
            .query_row(
                "SELECT receipt, recipient, body, reply_to
                   FROM group_message
                  WHERE group_id = ?1 AND sender = ?2 AND id = ?3",
                params![self.group_id.as_str(), sender, id],
                |row| {
                    Ok(PriorDelivery {
                        receipt: row.get(0)?,
                        recipient: row.get(1)?,
                        body: row.get(2)?,
                        reply_to: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(error::sql)
    }

    /// Whether `receipt` exists in this group and involves `seat_name` (if specified).
    pub fn can_reply_to(&self, receipt: i64, seat_name: Option<&str>) -> Result<bool, Error> {
        self.conn
            .query_row(
                "SELECT EXISTS (
                    SELECT 1 FROM group_message
                     WHERE group_id = ?1 AND receipt = ?2
                       AND (?3 IS NULL OR sender = ?3 OR recipient = ?3)
                 )",
                params![self.group_id.as_str(), receipt, seat_name],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Look up `(sender, recipient, request_id)` for `receipt` strictly within this group.
    pub fn message_reply_target(
        &self,
        receipt: i64,
    ) -> Result<Option<(String, String, Option<String>)>, Error> {
        self.conn
            .query_row(
                "SELECT sender, recipient, request_id
                   FROM group_message
                  WHERE group_id = ?1 AND receipt = ?2",
                params![self.group_id.as_str(), receipt],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(error::sql)
    }

    /// Mailbox counts for an implicit operator identity (such as `general`) strictly within this
    /// group.
    pub fn operator_mailbox(&self, name: &str) -> Result<Mailbox, Error> {
        operator_mailbox(self.conn, self.group_id, name)
    }

    /// Associate a newly inserted envelope in this group with the same-group receipt it answers.
    pub fn mark_reply(&self, receipt: i64, reply_to: i64) -> Result<(), Error> {
        let affected = self
            .conn
            .execute(
                "UPDATE group_message SET reply_to = ?3
                  WHERE group_id = ?1 AND receipt = ?2",
                params![self.group_id.as_str(), receipt, reply_to],
            )
            .map_err(error::sql)?;
        if affected == 0 {
            return Err(error::sql(cw_sqlite::rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    /// Insert an envelope into this group and allocate its per-group monotonic receipt.
    pub fn insert(
        &self,
        sender: &str,
        to: &str,
        id: &str,
        body: &str,
        sent: i64,
    ) -> Result<i64, Error> {
        let receipt = super::next_receipt(self.conn, self.group_id)?;
        self.conn
            .execute(
                "INSERT INTO group_message (group_id, receipt, sender, recipient, id, body, sent)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![self.group_id.as_str(), receipt, sender, to, id, body, sent],
            )
            .map_err(error::sql)?;
        Ok(receipt)
    }

    /// Undelivered mail stored up to `before`, oldest message first, one entry for each pair of
    /// owner and recipient. The owner is the sender, or the seat that added the watch.
    ///
    /// Mail produced by the watch name `except` is left out, and so is mail to `general`.
    pub fn undelivered_since(&self, before: i64, except: &str) -> Result<Vec<Undelivered>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT coalesce(watch_added_by, sender) AS owner, recipient,
                        min(receipt), min(sent), count(*)
                   FROM group_message
                  WHERE group_id = ?1 AND ack = 0 AND delivered IS NULL
                    AND sent <= ?2 AND recipient != ?4
                    AND (watch_name IS NULL OR watch_name != ?3)
                  GROUP BY owner, recipient
                  ORDER BY min(receipt) ASC",
            )
            .map_err(error::sql)?;
        stmt.query_map(
            params![self.group_id.as_str(), before, except, GENERAL],
            |row| {
                Ok(Undelivered {
                    owner: row.get(0)?,
                    recipient: row.get(1)?,
                    receipt: row.get(2)?,
                    sent: row.get(3)?,
                    count: row.get(4)?,
                })
            },
        )
        .map_err(error::sql)?
        .collect::<Result<_, _>>()
        .map_err(error::sql)
    }

    /// Whether the watch name `watch` produced an envelope `id` after `receipt`.
    pub fn has_watch_mail_after(&self, receipt: i64, watch: &str, id: &str) -> Result<bool, Error> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM group_message
                    WHERE group_id = ?1 AND receipt > ?2 AND watch_name = ?3 AND id = ?4)",
                params![self.group_id.as_str(), receipt, watch, id],
                |row| row.get(0),
            )
            .map_err(error::sql)
    }

    /// Attach trusted watch provenance to a newly inserted envelope in this group.
    pub fn mark_watch(&self, receipt: i64, name: &str, added_by: &str) -> Result<(), Error> {
        let affected = self
            .conn
            .execute(
                "UPDATE group_message SET watch_name = ?3, watch_added_by = ?4
                  WHERE group_id = ?1 AND receipt = ?2",
                params![self.group_id.as_str(), receipt, name, added_by],
            )
            .map_err(error::sql)?;
        if affected == 0 {
            return Err(error::sql(cw_sqlite::rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    /// Record that the operator sent a newly inserted envelope in this group from a terminal.
    pub fn mark_terminal(&self, receipt: i64) -> Result<(), Error> {
        let affected = self
            .conn
            .execute(
                "UPDATE group_message SET terminal = 1
                  WHERE group_id = ?1 AND receipt = ?2",
                params![self.group_id.as_str(), receipt],
            )
            .map_err(error::sql)?;
        if affected == 0 {
            return Err(error::sql(cw_sqlite::rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    /// Associate a newly inserted envelope in this group with a request stored in this group.
    pub fn mark_request(&self, receipt: i64, request_id: &str) -> Result<(), Error> {
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS (
                    SELECT 1 FROM group_request WHERE group_id = ?1 AND id = ?2
                 )",
                params![self.group_id.as_str(), request_id],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        if !exists {
            return Err(Failure::RequestNotFound(request_id.to_owned()).into());
        }
        let affected = self
            .conn
            .execute(
                "UPDATE group_message SET request_id = ?3
                  WHERE group_id = ?1 AND receipt = ?2",
                params![self.group_id.as_str(), receipt, request_id],
            )
            .map_err(error::sql)?;
        if affected == 0 {
            return Err(error::sql(cw_sqlite::rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    /// Acknowledge any unread envelopes associated with `request_id` for `seat_name` in this group.
    pub fn ack_request(&self, seat_name: &str, request_id: &str) -> Result<usize, Error> {
        self.conn
            .execute(
                "UPDATE group_message SET ack = 1
                  WHERE group_id = ?1 AND recipient = ?2
                    AND request_id = ?3 AND ack = 0",
                params![self.group_id.as_str(), seat_name, request_id],
            )
            .map_err(error::sql)
    }

    /// Next monotonic receipt number for this group within this write transaction.
    pub fn next_receipt(&self) -> Result<i64, Error> {
        super::peek_next_receipt(self.conn, self.group_id)
    }

    /// Record acknowledgement by the addressed seat strictly within this group.
    pub fn ack(&self, seat_name: &str, receipt: i64) -> Result<bool, Error> {
        self.conn
            .execute(
                "UPDATE group_message SET ack = 1
                  WHERE group_id = ?1 AND recipient = ?2 AND receipt = ?3",
                params![self.group_id.as_str(), seat_name, receipt],
            )
            .map(|affected| affected == 1)
            .map_err(error::sql)
    }

    /// Record acknowledgement only when `seat_name` is still active at `expected_generation`.
    pub fn ack_for_generation(
        &self,
        seat_name: &str,
        expected_generation: u64,
        receipt: i64,
    ) -> Result<bool, Error> {
        let _ = seat::verify_generation(self.conn, self.group_id, seat_name, expected_generation)?;
        self.ack(seat_name, receipt)
    }
}

fn operator_mailbox(conn: &Connection, group_id: &GroupId, name: &str) -> Result<Mailbox, Error> {
    conn.query_row(
        "SELECT
            (SELECT count(*) FROM group_message
              WHERE group_id = ?1 AND recipient = ?2 AND ack = 0 AND delivered IS NULL),
            (SELECT count(*) FROM group_message
              WHERE group_id = ?1 AND recipient = ?2 AND ack = 0)",
        params![group_id.as_str(), name],
        |row| {
            Ok(Mailbox {
                name: name.to_owned(),
                undelivered: row.get(0)?,
                unacknowledged: row.get(1)?,
                seen: 0,
            })
        },
    )
    .map_err(error::sql)
}
