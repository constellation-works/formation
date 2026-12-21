//! Append-only schema steps. The first two adopt pre-versioned Formation rooms.

mod artifact;
mod audit;
mod card;
mod duty;
mod grant;
mod group;
mod handoff;
mod home;
mod message;
mod procedure;
mod request;
mod room;
mod rule;
mod seat;
#[cfg(test)]
mod tests;
mod watch;

pub(crate) const SESSION_SCHEMA_VERSION: u32 = 4;

pub(crate) const SENT_SCHEMA_VERSION: u32 = 5;

pub(crate) const DELIVERED_SCHEMA_VERSION: u32 = 6;

pub(crate) const WATCH_SET_SCHEMA_VERSION: u32 = 8;

pub(crate) const WATCH_READER_SCHEMA_VERSION: u32 = 9;

pub(crate) const HOOK_STATE_SCHEMA_VERSION: u32 = 10;

pub(crate) const WATCH_MAIL_SCHEMA_VERSION: u32 = 11;

pub(crate) const HOOK_WAITER_SCHEMA_VERSION: u32 = 13;

pub(crate) const GRANT_SCHEMA_VERSION: u32 = 15;

pub(crate) const REQUEST_SCHEMA_VERSION: u32 = 16;

pub(crate) const REQUEST_HISTORY_SCHEMA_VERSION: u32 = 17;

pub(crate) const ROOM_CLOSE_SCHEMA_VERSION: u32 = 19;

pub(crate) const TERMINAL_MAIL_SCHEMA_VERSION: u32 = 21;

pub(crate) const GRANT_HOUSE_SCHEMA_VERSION: u32 = 22;

pub(crate) const REQUEST_MAIL_SCHEMA_VERSION: u32 = 23;

pub(crate) const REPLY_MAIL_SCHEMA_VERSION: u32 = 24;

pub(crate) const RULE_SCHEMA_VERSION: u32 = 26;

pub(crate) const CARD_SCHEMA_VERSION: u32 = 27;

pub(crate) const REQUEST_BINDS_SCHEMA_VERSION: u32 = 28;

pub(crate) const ROSTER_SEAT_WORKSPACE_SCHEMA_VERSION: u32 = 29;

pub(crate) const GROUP_SCHEMA_VERSION: u32 = 33;

pub(crate) const HOME_SCHEMA_VERSION: u32 = 1;

pub(crate) const HOME_COORDINATION_SCHEMA_VERSION: u32 = 2;

pub(crate) const HOME_SESSION_ROUTING_SCHEMA_VERSION: u32 = 3;

pub(crate) const HOME_ARTIFACT_SCHEMA_VERSION: u32 = 4;

pub(crate) const HOME_STAFFING_SCHEMA_VERSION: u32 = 5;

pub(crate) const HOME_ROSTER_UNIT_SCHEMA_VERSION: u32 = 6;

pub(crate) const HOME_PICKUP_SCHEMA_VERSION: u32 = 7;

pub(crate) const HOME_UNIT_SCHEMA_VERSION: u32 = 8;

pub(crate) const HOME_PICKUP_REPLACE_SCHEMA_VERSION: u32 = 10;

pub(crate) const HOME_DUTY_SCHEMA_VERSION: u32 = 11;

pub(crate) const HOME_MODE_SCHEMA_VERSION: u32 = 12;

pub(crate) const HOME_IMPORT_SCHEMA_VERSION: u32 = 13;

pub(crate) const HOME_HANDOFF_SCHEMA_VERSION: u32 = 14;

pub(crate) const HOME_PREDECESSOR_SCHEMA_VERSION: u32 = 15;

pub(crate) const HOME_PICKUP_INTENT_SCHEMA_VERSION: u32 = 16;

pub(super) const HOME_MIGRATIONS: &[cw_sqlite::Step] = &[
    home::CREATE,
    home::COORDINATION,
    home::SESSION_ROUTING,
    artifact::CREATE,
    home::STAFFING,
    home::ROSTER_UNIT,
    home::PICKUP,
    home::UNIT,
    home::PICKUP_ASSIGNMENT,
    home::PICKUP_REPLACE,
    duty::CREATE,
    home::MODE,
    home::IMPORT,
    handoff::CREATE,
    handoff::PREDECESSOR,
    home::PICKUP_INTENT,
];

pub(super) const MIGRATIONS: &[cw_sqlite::Step] = &[
    seat::CREATE,
    message::CREATE,
    audit::CREATE,
    seat::SESSION_BINDING,
    message::SENT,
    message::DELIVERED,
    watch::CREATE,
    watch::SET,
    watch::READER,
    seat::HOOK_STATE,
    message::WATCH_MAIL,
    watch::ABSENCE,
    seat::HOOK_WAITER,
    seat::ROSTER,
    grant::CREATE,
    request::CREATE,
    request::HISTORY,
    seat::ROSTER_DETAILS,
    room::CLOSE,
    seat::ADMIRAL,
    message::TERMINAL,
    grant::HOUSE,
    message::REQUEST,
    message::REPLY,
    seat::HOOK_PROVIDER,
    rule::CREATE,
    card::CREATE,
    request::BINDS,
    seat::ROSTER_WORKSPACES,
    procedure::CREATE,
    procedure::FAILED,
    grant::RETIRE_STANDING,
    group::CREATE,
];
