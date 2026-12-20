//! Owns record repositories over read and write transactions and may import contract,
//! driver, error, cw-base, cw-fs, cw-sqlite, serde, serde_json, sha2 and time.

pub(crate) mod artifact;
mod audit;
mod card;
mod duty;
mod grant;
pub(crate) mod group;
mod handoff;
pub(crate) mod home;
mod hook_waiter;
pub(crate) mod import;
mod message;
mod request;
pub(crate) mod room;
mod roster;
mod rule;
pub mod scaffold;
mod seat;
pub(crate) mod seat_dir;
pub(crate) mod session;
pub(crate) mod start_hold;
mod watch;
mod watch_reader;

use cw_sqlite::rusqlite::Connection;
use std::ops::Deref;

use crate::driver::sqlite;

pub use artifact::{GroupArtifactRead, HomeArtifactRead};
pub(crate) use audit::Audit;
pub use grant::{GrantMut, GrantRead};
pub use group::{GroupMut, GroupRead};
pub use home::{
    GroupAudit, GroupAuditRead, GroupCardMut, GroupCardRead, GroupGrantMut, GroupGrantRead,
    GroupHookWaiter, GroupHookWaiterRead, GroupMessages, GroupMessagesMut, GroupRequestMut,
    GroupRequestRead, GroupRosterRead, GroupRosterSeats, GroupRuleMut, GroupRuleRead, GroupSeats,
    GroupSeatsRead, GroupSnapshot, GroupTx, GroupWatch, GroupWatchLease, GroupWatchRead,
    HomeGroupMut, HomeGroupRead, HomeSnapshot, HomeTransferMut, HomeTransferRead, HomeTx,
};
pub use hook_waiter::{HookWaiter, HookWaiterRead};
pub use message::{LogQuery, PriorDelivery};
pub(crate) use message::{Messages, MessagesMut};
pub use request::{RequestMut, RequestRead};
pub use roster::{RosterRead, RosterSeat, RosterSeats};
pub use rule::{RuleMut, RuleRead};
pub use seat::{Seats, SeatsRead};
pub use session::{SessionPointer, SessionRoute};
pub use watch::{Watch, WatchRead};
pub use watch_reader::WatchLease;

pub(crate) enum SnapshotReader {
    Room(cw_sqlite::Reader),
    Archive { conn: Box<Connection>, version: u32 },
}

impl SnapshotReader {
    pub(crate) fn version(&self) -> u32 {
        match self {
            Self::Room(reader) => reader.version(),
            Self::Archive { version, .. } => *version,
        }
    }
}

impl Deref for SnapshotReader {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Self::Room(reader) => reader,
            Self::Archive { conn, .. } => conn,
        }
    }
}

/// One committed version of the room.
pub struct Snapshot {
    pub(crate) reader: SnapshotReader,
}

impl Snapshot {
    /// First successful join recorded by the room, if available.
    pub fn first_join(&self) -> Result<Option<String>, cw_base::Error> {
        if self.reader.version() < 3 {
            return Ok(None);
        }
        audit::first_join(&self.reader)
    }

    /// Close time and seat, if the room has been closed.
    pub fn closure(&self) -> Result<Option<(i64, String)>, cw_base::Error> {
        if !sqlite::has_room_close(self.reader.version()) {
            return Ok(None);
        }
        room::closure(&self.reader)
    }

    /// Versioned group record, compatibility format and history visible at the snapshot.
    pub fn group(&self) -> GroupRead<'_> {
        let version = self.reader.version();
        GroupRead {
            conn: &self.reader,
            schema_version: version,
            has_group: sqlite::has_group(version),
            has_room_close: sqlite::has_room_close(version),
        }
    }

    /// Applied roster visible at the snapshot.
    pub fn roster(&self) -> RosterRead<'_> {
        RosterRead {
            conn: &self.reader,
            available: self.reader.version() >= 14,
            details: self.reader.version() >= 18,
            card: sqlite::has_card(self.reader.version()),
            seat_workspaces: sqlite::has_roster_seat_workspace(self.reader.version()),
        }
    }

    /// Filed card lines visible at the snapshot.
    pub fn cards(&self) -> card::CardRead<'_> {
        card::CardRead {
            conn: &self.reader,
            available: sqlite::has_card(self.reader.version()),
        }
    }

    /// Room grants visible at the snapshot.
    pub fn grants(&self) -> GrantRead<'_> {
        GrantRead {
            conn: &self.reader,
            available: sqlite::has_grant(self.reader.version()),
            house: sqlite::has_grant_house(self.reader.version()),
        }
    }

    /// House subjects and room rules visible at the snapshot.
    pub fn rules(&self) -> RuleRead<'_> {
        RuleRead {
            conn: &self.reader,
            available: sqlite::has_rule(self.reader.version()),
        }
    }

    /// Room requests visible at the snapshot.
    pub fn requests(&self) -> RequestRead<'_> {
        RequestRead {
            conn: &self.reader,
            available: sqlite::has_request(self.reader.version()),
            history: sqlite::has_request_history(self.reader.version()),
            binds: sqlite::has_request_binds(self.reader.version()),
        }
    }

    /// Seats visible at the snapshot.
    pub fn seats(&self) -> SeatsRead<'_> {
        SeatsRead {
            conn: &self.reader,
            has_session_column: sqlite::has_session_column(self.reader.version()),
            has_hook_state: sqlite::has_hook_state(self.reader.version()),
            has_delivered: sqlite::has_delivered_column(self.reader.version()),
        }
    }

    /// The watch set visible at the snapshot.
    pub fn watch(&self) -> WatchRead<'_> {
        WatchRead {
            conn: &self.reader,
            has_set: sqlite::has_watch_set(self.reader.version()),
            has_reader: sqlite::has_watch_reader(self.reader.version()),
            has_notice: sqlite::has_watch_mail(self.reader.version()),
        }
    }

    /// Hook waiter leases visible at the snapshot.
    pub fn hook_waiter(&self) -> HookWaiterRead<'_> {
        HookWaiterRead {
            conn: &self.reader,
            has_table: sqlite::has_hook_waiter(self.reader.version()),
        }
    }

    /// Messages visible at the snapshot.
    pub fn messages(&self) -> Messages<'_> {
        Messages {
            conn: &self.reader,
            has_sent_column: sqlite::has_sent_column(self.reader.version()),
            has_delivered_column: sqlite::has_delivered_column(self.reader.version()),
            has_watch_mail: sqlite::has_watch_mail(self.reader.version()),
            has_terminal_mail: sqlite::has_terminal_mail(self.reader.version()),
            has_request_mail: sqlite::has_request_mail(self.reader.version()),
            has_reply_mail: sqlite::has_reply_mail(self.reader.version()),
        }
    }
}

/// One atomic room update.
pub struct Tx<'a> {
    pub(crate) conn: &'a Connection,
}

impl Tx<'_> {
    /// Close time and seat inside this write transaction.
    pub fn closure(&self) -> Result<Option<(i64, String)>, cw_base::Error> {
        room::closure(self.conn)
    }

    /// Record the first and only close of this room.
    pub fn close_room(&self, at: i64, seat: &str) -> Result<(), cw_base::Error> {
        room::close(self.conn, at, seat)
    }

    /// Versioned group record and transaction history inside this write transaction.
    pub fn group(&self) -> GroupMut<'_> {
        GroupMut { conn: self.conn }
    }

    /// Applied roster records in this transaction.
    pub fn roster(&self) -> RosterSeats<'_> {
        RosterSeats { conn: self.conn }
    }

    /// Filed cards inside this write transaction.
    pub fn cards(&self) -> card::CardMut<'_> {
        card::CardMut { conn: self.conn }
    }

    /// Room grant records in this transaction.
    pub fn grants(&self) -> GrantMut<'_> {
        GrantMut { conn: self.conn }
    }

    /// House subject and room rule records in this transaction.
    pub fn rules(&self) -> RuleMut<'_> {
        RuleMut { conn: self.conn }
    }

    /// Room request records in this transaction.
    pub fn requests(&self) -> RequestMut<'_> {
        RequestMut { conn: self.conn }
    }

    /// Seat records in this transaction.
    pub fn seats(&self) -> Seats<'_> {
        Seats { conn: self.conn }
    }

    /// Per-seat hook waiter lease records in this transaction.
    pub fn hook_waiter(&self) -> HookWaiter<'_> {
        HookWaiter { conn: self.conn }
    }

    /// Message records in this transaction.
    pub fn messages(&self) -> MessagesMut<'_> {
        MessagesMut { conn: self.conn }
    }

    /// Lease and standby records in this transaction.
    pub fn watch_reader(&self) -> WatchLease<'_> {
        WatchLease { conn: self.conn }
    }

    /// Audit records in this transaction.
    pub fn audit(&self) -> Audit<'_> {
        Audit { conn: self.conn }
    }

    /// The watch set, deduplication and failure records in this transaction.
    pub fn watch(&self) -> Watch<'_> {
        Watch { conn: self.conn }
    }
}

#[cfg(test)]
mod tests;
