//! Per-home Formation database record shapes, metadata and compatibility entries.

use serde::{Deserialize, Serialize};

use super::group::{GroupId, GroupIdOrigin, OpeningAttempt, StoreFormat};

/// Canonical SQLite database file stored inside a Formation home directory.
pub const HOME_DB_FILENAME: &str = "formation.sqlite3";

/// Supported per-home database container format version.
pub const HOME_FORMAT_VERSION: u32 = 1;

/// Version metadata recorded by a Formation home database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeStoreInfo {
    /// Stored home container format version (`home_store.format_version`).
    pub format_version: u32,
    /// SQLite `PRAGMA user_version` visible in the snapshot.
    pub schema_version: u32,
}

/// Immutable opening attempt bound uniquely to one group within a Formation home.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningAttemptRecord {
    /// Idempotency key for this opening attempt.
    pub attempt: OpeningAttempt,
    /// Stable group identifier bound to this attempt.
    pub group_id: GroupId,
    /// How `group_id` was issued.
    pub id_origin: GroupIdOrigin,
    /// Group format version requested at opening.
    pub format_version: u32,
    /// Optional scope title recorded at opening.
    pub title: Option<String>,
    /// Reason recorded on opening.
    pub reason: String,
    /// Affected IDs recorded on opening.
    pub affected_ids: Vec<String>,
    /// Evidence references recorded on opening.
    pub evidence_refs: Vec<String>,
    /// Unix timestamp in seconds when the opening attempt committed.
    pub opened_at: i64,
    /// Actor that opened the group, if known.
    pub opened_by: Option<String>,
}

/// Compatibility classification of a legacy room or interim singleton group under `<home>/rooms/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatRoomEntry {
    /// Validated directory name under `<home>/rooms/`.
    pub name: String,
    /// Detected legacy room or interim singleton group format.
    pub format: StoreFormat,
}
