//! Open the Formation database with a bounded write wait.

mod schema;

use std::path::Path;
use std::time::Duration;

use crate::contract::HOME_DB_FILENAME;

pub(crate) fn open(root: &Path) -> cw_sqlite::Db {
    cw_sqlite::Db::new(root.join("inbox.sqlite3"), schema::MIGRATIONS)
        .lock_wait(Duration::from_secs(5))
}

pub(crate) fn open_home(root: &Path, lock_wait: Duration) -> cw_sqlite::Db {
    cw_sqlite::Db::new(root.join(HOME_DB_FILENAME), schema::HOME_MIGRATIONS).lock_wait(lock_wait)
}

pub(crate) fn has_session_column(version: u32) -> bool {
    version >= schema::SESSION_SCHEMA_VERSION
}

pub(crate) fn has_sent_column(version: u32) -> bool {
    version >= schema::SENT_SCHEMA_VERSION
}

pub(crate) fn has_delivered_column(version: u32) -> bool {
    version >= schema::DELIVERED_SCHEMA_VERSION
}

pub(crate) fn has_watch_set(version: u32) -> bool {
    version >= schema::WATCH_SET_SCHEMA_VERSION
}

pub(crate) fn has_watch_reader(version: u32) -> bool {
    version >= schema::WATCH_READER_SCHEMA_VERSION
}

pub(crate) fn has_hook_state(version: u32) -> bool {
    version >= schema::HOOK_STATE_SCHEMA_VERSION
}

pub(crate) fn has_watch_mail(version: u32) -> bool {
    version >= schema::WATCH_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_hook_waiter(version: u32) -> bool {
    version >= schema::HOOK_WAITER_SCHEMA_VERSION
}

pub(crate) fn has_grant(version: u32) -> bool {
    version >= schema::GRANT_SCHEMA_VERSION
}

pub(crate) fn has_grant_house(version: u32) -> bool {
    version >= schema::GRANT_HOUSE_SCHEMA_VERSION
}

pub(crate) fn has_request(version: u32) -> bool {
    version >= schema::REQUEST_SCHEMA_VERSION
}

pub(crate) fn has_request_history(version: u32) -> bool {
    version >= schema::REQUEST_HISTORY_SCHEMA_VERSION
}

pub(crate) fn has_room_close(version: u32) -> bool {
    version >= schema::ROOM_CLOSE_SCHEMA_VERSION
}

pub(crate) fn has_terminal_mail(version: u32) -> bool {
    version >= schema::TERMINAL_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_request_mail(version: u32) -> bool {
    version >= schema::REQUEST_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_reply_mail(version: u32) -> bool {
    version >= schema::REPLY_MAIL_SCHEMA_VERSION
}

pub(crate) fn has_rule(version: u32) -> bool {
    version >= schema::RULE_SCHEMA_VERSION
}

pub(crate) fn has_card(version: u32) -> bool {
    version >= schema::CARD_SCHEMA_VERSION
}

pub(crate) fn has_request_binds(version: u32) -> bool {
    version >= schema::REQUEST_BINDS_SCHEMA_VERSION
}

pub(crate) fn has_roster_seat_workspace(version: u32) -> bool {
    version >= schema::ROSTER_SEAT_WORKSPACE_SCHEMA_VERSION
}

pub(crate) fn has_group(version: u32) -> bool {
    version >= schema::GROUP_SCHEMA_VERSION
}

pub(crate) fn has_home_store(version: u32) -> bool {
    version >= schema::HOME_SCHEMA_VERSION
}

pub(crate) fn has_home_coordination(version: u32) -> bool {
    version >= schema::HOME_COORDINATION_SCHEMA_VERSION
}

pub(crate) fn has_home_session_routing(version: u32) -> bool {
    version >= schema::HOME_SESSION_ROUTING_SCHEMA_VERSION
}

pub(crate) fn has_home_artifact(version: u32) -> bool {
    version >= schema::HOME_ARTIFACT_SCHEMA_VERSION
}
