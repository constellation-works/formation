//! formation-core owns Formation apps and their shared runtime and may import
//! formation-store, cw-base, time, tracing, serde, serde_json, sha2, thiserror and toml.

pub mod app;
mod composition;
mod runtime;
#[cfg(test)]
mod tests;

pub use app::roster::Summary;
pub use composition::Env;
pub use cw_base::Error;
pub use cw_base::Kind;
