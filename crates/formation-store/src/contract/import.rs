//! Preview and publication records for importing an archived room.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::GroupId;

/// One private legacy file preserved in the source and the recovery backup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFile {
    /// Relative path within the source room.
    pub path: String,
    /// Number of verified bytes.
    pub size: u64,
    /// Digest of the complete file.
    pub sha256: String,
}

/// Read-only inventory of a closed source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportPreview {
    /// Source directory under rooms/.
    pub room: String,
    /// Logical historical group identity.
    pub group: GroupId,
    /// Source SQLite schema version.
    pub schema_version: u32,
    /// Digest binding the database contents and private file inventory.
    pub fingerprint: String,
    /// Number of committed rows by source table.
    pub counts: BTreeMap<String, u64>,
    /// Inert files retained in the original and backup.
    pub files: Vec<ImportFile>,
    /// Whether the same source was already published.
    pub imported: bool,
}

/// Published recovery manifest stored atomically with the historical group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportManifest {
    /// Frozen preview identity and counts.
    pub source: ImportPreview,
    /// Digest of the standalone recoverable SQLite database.
    pub database_sha256: String,
    /// Artifact IDs selected and saved during this import.
    pub artifacts: BTreeMap<String, String>,
}

/// Explicit import confirmation.
pub struct ImportRoom<'a> {
    /// Named source directory, without paths.
    pub room: &'a str,
    /// Fingerprint from preview.
    pub fingerprint: &'a str,
    /// Exact relative names of legacy files to publish as historical artifacts.
    pub evidence: &'a [String],
    /// Timestamp of the publication attempt.
    pub at: i64,
}
