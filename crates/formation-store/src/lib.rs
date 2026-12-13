//! formation-store owns Formation record contracts and transactional storage and may import
//! cw-base, cw-fs, cw-sqlite, time, serde, serde_json and thiserror.

pub mod contract;
mod driver;
mod error;
mod repository;
mod store;

pub use contract::roster::{DecodeError, Role, Roster, decode};
pub use contract::{InvalidSessionId, SessionId};
pub use repository::scaffold;
pub use repository::{
    GrantMut, GrantRead, HookWaiter, HookWaiterRead, LogQuery, PriorDelivery, ProcedureMut,
    ProcedureRead, RequestMut, RequestRead, RosterRead, RosterSeat, RosterSeats, RuleMut, RuleRead,
    Seats, SeatsRead, SessionPointer, SessionRoute, Snapshot, Tx, Watch, WatchLease, WatchRead,
};
pub use store::Store;
