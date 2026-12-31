//! Owns Formation application entry points and may import composition, runtime,
//! formation-store, cw-base, time, tracing, serde, serde_json, sha2,
//! thiserror and toml.

pub(crate) mod artifact;
pub mod duty;
pub mod grant;
pub mod group;
pub mod hook;
pub mod init;
pub mod mail;
mod platoon;
pub mod rank;
pub(crate) mod redact;
pub mod request;
pub mod roster;
mod seat_view;
pub mod status;
pub mod unit;
pub mod update;
mod wake;
pub mod watch;
