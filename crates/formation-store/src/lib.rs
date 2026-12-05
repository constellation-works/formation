//! formation-store owns Formation record contracts and transactional storage and may import
//! cw-base, cw-fs and cw-sqlite.

pub mod contract;
mod driver;
mod error;
mod repository;
mod store;

pub use contract::roster::{DecodeError, Role, Roster, decode};
pub use contract::{InvalidSessionId, SessionId};
pub use repository::{
    GrantMut, GrantRead, HookWaiter, HookWaiterRead, LogQuery, PriorDelivery, RequestMut,
    RequestRead, RosterRead, RosterSeat, RosterSeats, Seats, SeatsRead, SessionPointer,
    SessionRoute, Snapshot, Tx, Watch, WatchLease, WatchRead,
};
pub use store::Store;
