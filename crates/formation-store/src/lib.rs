//! formation-store owns Formation record contracts and transactional storage and may import
//! cw-base, cw-fs, cw-sqlite, time, serde, serde_json and thiserror.

pub mod contract;
mod driver;
mod error;
mod repository;
mod store;

pub use contract::roster::{DecodeError, Role, Roster, decode};
pub use contract::{
    GroupId, InvalidGroupId, InvalidOpeningAttempt, InvalidSessionId, OpeningAttempt, SessionId,
};
pub use repository::scaffold;
pub use repository::{
    GrantMut, GrantRead, GroupAudit, GroupAuditRead, GroupCardMut, GroupCardRead, GroupGrantMut,
    GroupGrantRead, GroupHookWaiter, GroupHookWaiterRead, GroupMessages, GroupMessagesMut,
    GroupMut, GroupRead, GroupRequestMut, GroupRequestRead, GroupRosterRead, GroupRosterSeats,
    GroupRuleMut, GroupRuleRead, GroupSeats, GroupSeatsRead, GroupSnapshot, GroupTx, GroupWatch,
    GroupWatchLease, GroupWatchRead, HomeGroupMut, HomeGroupRead, HomeSnapshot, HomeTransferMut,
    HomeTransferRead, HomeTx, HookWaiter, HookWaiterRead, LogQuery, PriorDelivery, RequestMut,
    RequestRead, RosterRead, RosterSeat, RosterSeats, RuleMut, RuleRead, Seats, SeatsRead,
    SessionPointer, SessionRoute, Snapshot, Tx, Watch, WatchLease, WatchRead,
};
pub use store::{HomeStore, Store};
