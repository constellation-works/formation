//! Immutable verification artifact record shapes, identifiers, visibility, access scope and
//! backup manifest contracts.

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;
use std::path::Path;

use super::SessionId;
use super::bounded_identifier;
use super::group::GroupId;

/// Supported home backup manifest format version.
pub const ARTIFACT_BACKUP_MANIFEST_VERSION: u32 = 1;

/// Default maximum regular-file size accepted when persisting one artifact (64 MiB).
pub const DEFAULT_MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;

/// Longest artifact operation idempotency key, in bytes, accepted by [`artifact_operation_id`].
pub const MAX_ARTIFACT_OPERATION_ID_LEN: usize = 128;

/// Longest stored artifact filename, in bytes, accepted by [`artifact_file_name`].
pub const MAX_ARTIFACT_FILE_NAME_LEN: usize = 128;

/// Invalid artifact identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidArtifactId;

impl fmt::Display for InvalidArtifactId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "invalid artifact id (use 1-96 ASCII letters, digits, hyphens or underscores)",
        )
    }
}

impl std::error::Error for InvalidArtifactId {}

/// Stable, validated artifact identifier safe to use as a directory component under
/// `groups/<group_id>/artifacts/<artifact_id>/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ArtifactId(String);

impl ArtifactId {
    /// Validate and construct an artifact identifier.
    ///
    /// # Errors
    /// Returns [`InvalidArtifactId`] when the value is empty, longer than 96 bytes or contains
    /// characters outside ASCII letters, digits, hyphens and underscores.
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidArtifactId> {
        let value = value.into();
        if artifact_id(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidArtifactId)
        }
    }

    /// Borrow the validated artifact identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ArtifactId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ArtifactId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ArtifactId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

/// Invalid artifact operation idempotency key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidArtifactOperationId;

impl fmt::Display for InvalidArtifactOperationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "invalid artifact operation id (use 1-128 ASCII letters, digits, hyphens or \
             underscores)",
        )
    }
}

impl std::error::Error for InvalidArtifactOperationId {}

/// Validated idempotency key for one artifact persistence operation within a group.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ArtifactOperationId(String);

impl ArtifactOperationId {
    /// Validate and construct an artifact operation key.
    ///
    /// # Errors
    /// Returns [`InvalidArtifactOperationId`] when the value is empty, longer than 128 bytes or
    /// contains characters outside ASCII letters, digits, hyphens and underscores.
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidArtifactOperationId> {
        let value = value.into();
        if artifact_operation_id(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidArtifactOperationId)
        }
    }

    /// Borrow the validated operation key.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ArtifactOperationId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ArtifactOperationId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ArtifactOperationId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

/// Invalid stored artifact filename.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidArtifactFileName;

impl fmt::Display for InvalidArtifactFileName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "invalid artifact file name (use 1-128 ASCII letters, digits, dots, hyphens or \
             underscores, starting with a letter or digit, with no `..` or trailing dot)",
        )
    }
}

impl std::error::Error for InvalidArtifactFileName {}

/// Safe single-component filename stored inside `groups/<group_id>/artifacts/<artifact_id>/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ArtifactFileName(String);

impl ArtifactFileName {
    /// Validate and construct a safe artifact filename.
    ///
    /// # Errors
    /// Returns [`InvalidArtifactFileName`] for empty names, path separators, traversal sequences,
    /// dotfiles, leading hyphens, whitespace, control characters or oversized names.
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidArtifactFileName> {
        let value = value.into();
        if artifact_file_name(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidArtifactFileName)
        }
    }

    /// Borrow the validated filename.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ArtifactFileName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ArtifactFileName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ArtifactFileName {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

/// Lifecycle status of an artifact persistence intent in the home database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactStatus {
    /// Intent recorded before durable file publication and read-back verification complete.
    Pending,
    /// Bytes published privately and verified against SHA-256 and byte count (or restricted
    /// reference committed).
    Ready,
    /// Staging, publication or verification failed; retry reconciles the same intent.
    Failed,
}

impl ArtifactStatus {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "ready" => Some(Self::Ready),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    /// Stable wire value of this artifact status.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

/// Visibility and storage policy recorded for an artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactVisibility {
    /// Private file under `groups/<id>/artifacts/`; readable only by the originating group's
    /// verified seats and local operator inspection.
    GroupPrivate,
    /// Private file under `groups/<id>/artifacts/`; readable by the originating group, authorized
    /// successor groups citing `(source_group, artifact_id)` without copying bytes, and local
    /// operator inspection.
    Handoff,
    /// Opaque reference to restricted material held in an authorized external store; stores no
    /// local bytes under `groups/<id>/artifacts/` and never inlines content in exports.
    RestrictedReference,
}

impl ArtifactVisibility {
    /// Parse a stored wire value.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "group_private" => Some(Self::GroupPrivate),
            "handoff" => Some(Self::Handoff),
            "restricted_reference" => Some(Self::RestrictedReference),
            _ => None,
        }
    }

    /// Stable wire value of this visibility policy.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GroupPrivate => "group_private",
            Self::Handoff => "handoff",
            Self::RestrictedReference => "restricted_reference",
        }
    }

    /// Whether this visibility stores private file bytes under `groups/<id>/artifacts/`.
    #[must_use]
    pub const fn stores_local_bytes(self) -> bool {
        match self {
            Self::GroupPrivate | Self::Handoff => true,
            Self::RestrictedReference => false,
        }
    }
}

/// Immutable source binding and attribution recorded when an artifact is persisted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactAttribution {
    /// Derived from a verified active seat occupant in the originating group.
    VerifiedSeat {
        /// Originating seat identifier within `group_id`.
        seat_id: String,
        /// Monotonic occupant generation verified when persisting the artifact.
        occupant_generation: u64,
        /// Verified host session bound to the seat, if any.
        session_id: Option<SessionId>,
    },
    /// Preserved from a historical room import without inventing unavailable occupant identities.
    HistoricalImport {
        /// Legacy room or source store identifier.
        source_room: String,
        /// Safe relative path inside the historical source.
        source_path: String,
        /// Originating seat name recorded by the legacy source, or `None` when unknown.
        source_seat: Option<String>,
    },
}

/// Caller-supplied attribution binding verified before recording an artifact intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactAuthorRequest<'a> {
    /// Active seat occupant verified against `group_seat` and `group_session_route`.
    VerifiedSeat {
        /// Originating seat identifier within `group_id`.
        seat_id: &'a str,
        /// Expected current occupant generation.
        occupant_generation: u64,
        /// Host session bound to `seat_id` (required when the seat holds a session).
        session_id: Option<&'a SessionId>,
    },
    /// Selected evidence imported from a closed historical room without fabricating unavailable
    /// occupant generations or host sessions.
    HistoricalImport {
        /// Validated legacy room identifier.
        source_room: &'a str,
        /// Safe relative provenance path inside the historical source.
        source_path: &'a str,
        /// Originating seat name if known in the legacy source, or `None` when unknown.
        source_seat: Option<&'a str>,
    },
}

/// Source payload described by a [`SaveArtifact`] request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactSource<'a> {
    /// Regular local file copied privately into `groups/<id>/artifacts/<artifact_id>/<file_name>`.
    File {
        /// Path to the regular source file (never followed if symlink, never deleted).
        path: &'a Path,
        /// Optional explicit stored filename; defaults to `path.file_name()` when `None`.
        file_name: Option<&'a ArtifactFileName>,
        /// Optional size cap in bytes; defaults to [`DEFAULT_MAX_ARTIFACT_BYTES`].
        max_bytes: Option<u64>,
    },
    /// Locally generated evidence to publish without a temporary input file.
    Bytes {
        /// Exact evidence bytes to publish.
        bytes: &'a [u8],
        /// Safe stored filename.
        file_name: &'a ArtifactFileName,
    },
    /// Opaque reference to restricted material held in an authorized external store.
    RestrictedReference {
        /// Non-empty opaque identifier in the external authorized store.
        opaque_ref: &'a str,
        /// Safe display/reference filename recorded in metadata.
        file_name: &'a ArtifactFileName,
        /// Original source label recorded in metadata.
        original_name: &'a str,
        /// Known byte size of the external material, if supplied.
        byte_size: Option<u64>,
        /// Known lowercase hex SHA-256 of the external material, if supplied.
        sha256: Option<&'a str>,
    },
}

/// Request to persist one durable verification artifact or restricted reference.
#[derive(Clone, Copy, Debug)]
pub struct SaveArtifact<'a> {
    /// Originating group that owns the artifact.
    pub group_id: &'a GroupId,
    /// Caller idempotency key used to reconcile retries and reject conflicting reuses.
    pub operation_id: &'a ArtifactOperationId,
    /// Source file or external restricted reference to record.
    pub source: ArtifactSource<'a>,
    /// Verified live seat occupant or historical import provenance.
    pub attribution: ArtifactAuthorRequest<'a>,
    /// Visibility policy controlling cross-group citation and local storage.
    pub visibility: ArtifactVisibility,
    /// Optional task or work reference linked to this artifact.
    pub task_ref: Option<&'a str>,
    /// Optional group revision linked to this artifact.
    pub group_revision: Option<u64>,
    /// Unix timestamp in seconds supplied by the caller.
    pub at: i64,
}

/// Outcome of persisting an artifact operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveArtifactOutcome {
    /// First completed publication for this `(group_id, operation_id)`.
    Created(ArtifactRecord),
    /// Retry reconciled an existing matching intent (already ready or recovered from failure).
    Reconciled(ArtifactRecord),
}

impl SaveArtifactOutcome {
    /// Borrow the committed artifact metadata record.
    #[must_use]
    pub fn record(&self) -> &ArtifactRecord {
        match self {
            Self::Created(record) | Self::Reconciled(record) => record,
        }
    }

    /// Consume the outcome and return its committed artifact record.
    #[must_use]
    pub fn into_record(self) -> ArtifactRecord {
        match self {
            Self::Created(record) | Self::Reconciled(record) => record,
        }
    }
}

/// Immutable artifact metadata record stored in the home SQLite database.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    /// Originating group that owns this artifact.
    pub group_id: GroupId,
    /// Generated immutable artifact identifier.
    pub artifact_id: ArtifactId,
    /// Idempotency key that created or reconciled this artifact.
    pub operation_id: ArtifactOperationId,
    /// Current intent/publication lifecycle status.
    pub status: ArtifactStatus,
    /// Safe filename under `groups/<group_id>/artifacts/<artifact_id>/`.
    pub file_name: ArtifactFileName,
    /// Original source filename recorded at save time.
    pub original_name: String,
    /// Immutable verified-seat attribution or historical import provenance.
    pub attribution: ArtifactAttribution,
    /// Visibility and storage policy.
    pub visibility: ArtifactVisibility,
    /// Opaque external store reference when `visibility` is
    /// [`ArtifactVisibility::RestrictedReference`].
    pub opaque_ref: Option<String>,
    /// Verified byte count of the persisted file (or optional external size).
    pub byte_size: Option<u64>,
    /// Verified lowercase hex SHA-256 digest of the persisted file (or optional external digest).
    pub sha256: Option<String>,
    /// Optional linked task reference.
    pub task_ref: Option<String>,
    /// Optional linked group revision.
    pub group_revision: Option<u64>,
    /// Unix timestamp in seconds when the pending intent was first recorded.
    pub created_at: i64,
    /// Unix timestamp in seconds when the published bytes passed read-back verification.
    pub published_at: Option<i64>,
    /// Last staging or verification failure recorded when status is [`ArtifactStatus::Failed`].
    pub last_error: Option<String>,
}

impl ArtifactRecord {
    /// Verified seat author for live artifacts; `None` for historical imports so unavailable
    /// identities are never fabricated.
    #[must_use]
    pub fn author(&self) -> Option<&str> {
        match &self.attribution {
            ArtifactAttribution::VerifiedSeat { seat_id, .. } => Some(seat_id.as_str()),
            ArtifactAttribution::HistoricalImport { .. } => None,
        }
    }

    /// Build a portable export/handoff citation that never inlines private file content.
    #[must_use]
    pub fn to_export_ref(&self) -> ArtifactRef {
        ArtifactRef {
            group_id: self.group_id.clone(),
            artifact_id: self.artifact_id.clone(),
            file_name: self.file_name.clone(),
            visibility: self.visibility,
            opaque_ref: self.opaque_ref.clone(),
            byte_size: self.byte_size,
            sha256: self.sha256.clone(),
        }
    }
}

/// Portable artifact citation suitable for handoffs and exports without inlining private bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRef {
    /// Originating group identifier.
    pub group_id: GroupId,
    /// Immutable artifact identifier.
    pub artifact_id: ArtifactId,
    /// Safe filename recorded for this artifact.
    pub file_name: ArtifactFileName,
    /// Visibility policy of the artifact.
    pub visibility: ArtifactVisibility,
    /// Opaque external reference for restricted artifacts, if applicable.
    pub opaque_ref: Option<String>,
    /// Verified byte count, if known.
    pub byte_size: Option<u64>,
    /// Verified lowercase hex SHA-256 digest, if known.
    pub sha256: Option<String>,
}

/// Caller scope enforced before reading, listing or verifying artifacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtifactAccess<'a> {
    /// Active seat occupant verified against `group_seat` and `group_session_route`.
    VerifiedSeat {
        /// Group the caller belongs to.
        group_id: &'a GroupId,
        /// Seat identifier within `group_id`.
        seat_id: &'a str,
        /// Expected current occupant generation.
        occupant_generation: u64,
        /// Host session bound to `seat_id` (required when the seat holds a session).
        session_id: Option<&'a SessionId>,
    },
    /// Verified active seat in a successor group citing an artifact from a prior group without
    /// copying or moving it.
    SuccessorGroup {
        /// Active successor group reading the cited evidence.
        successor_group_id: &'a GroupId,
        /// Seat identifier within `successor_group_id`.
        seat_id: &'a str,
        /// Expected current occupant generation in `successor_group_id`.
        occupant_generation: u64,
        /// Host session bound to `seat_id` (required when the seat holds a session).
        session_id: Option<&'a SessionId>,
    },
    /// Local operator inspection outside a joined seat (close/pickup audit, backup/restore).
    Operator,
}

/// Successful integrity verification result for one artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactVerification {
    /// Verified database record.
    pub record: ArtifactRecord,
    /// Verified byte count read back from disk (`None` for restricted external references).
    pub verified_byte_size: Option<u64>,
    /// Verified lowercase hex SHA-256 read back from disk (`None` for restricted references).
    pub verified_sha256: Option<String>,
}

/// Integrity metadata for one file recorded inside a [`HomeBackupManifest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupFileEntry {
    /// Relative path inside the backup directory.
    pub relative_path: String,
    /// Exact byte length of the backed-up file.
    pub byte_size: u64,
    /// Lowercase hex SHA-256 digest of the backed-up file.
    pub sha256: String,
}

/// Integrity metadata for one ready artifact included in a [`HomeBackupManifest`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupArtifactEntry {
    /// Originating group identifier.
    pub group_id: GroupId,
    /// Immutable artifact identifier.
    pub artifact_id: ArtifactId,
    /// Safe artifact filename.
    pub file_name: ArtifactFileName,
    /// Visibility policy recorded in the database.
    pub visibility: ArtifactVisibility,
    /// Opaque external reference for restricted artifacts, if applicable.
    pub opaque_ref: Option<String>,
    /// Relative path inside the backup directory (`None` for restricted references).
    pub relative_path: Option<String>,
    /// Verified byte length (`None` only for restricted references without a known size).
    pub byte_size: Option<u64>,
    /// Verified lowercase hex SHA-256 digest (`None` only for restricted references without one).
    pub sha256: Option<String>,
}

/// Single consistent manifest tying a backed-up `formation.sqlite3` snapshot to its durable
/// artifact files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeBackupManifest {
    /// Manifest format version ([`ARTIFACT_BACKUP_MANIFEST_VERSION`]).
    pub manifest_version: u32,
    /// Unix timestamp in seconds when the backup was created.
    pub created_at: i64,
    /// Home database container format version recorded in `home_store`.
    pub home_format_version: u32,
    /// SQLite `PRAGMA user_version` recorded in the backed-up database.
    pub schema_version: u32,
    /// Backed-up SQLite database snapshot metadata.
    pub database: BackupFileEntry,
    /// Ready artifacts present in the backed-up database snapshot, ordered by
    /// `(group_id, artifact_id)`.
    pub artifacts: Vec<BackupArtifactEntry>,
    /// Imported room recovery trees referenced by this snapshot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imports: Vec<super::import::ImportManifest>,
}

/// Verification summary returned after restoring a Formation home from a backup manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeRestoreReport {
    /// Manifest format version verified during restore.
    pub manifest_version: u32,
    /// Restored home database container format version.
    pub home_format_version: u32,
    /// Restored SQLite schema version.
    pub schema_version: u32,
    /// Verified SHA-256 digest of the restored `formation.sqlite3`.
    pub database_sha256: String,
    /// Number of versioned groups present in the restored database.
    pub group_count: usize,
    /// Number of file-backed artifacts restored and verified by SHA-256 and byte count.
    pub verified_file_artifacts: usize,
    /// Number of restricted-reference artifacts verified against the manifest and database.
    pub verified_restricted_references: usize,
}

/// Whether `value` is a valid artifact identifier (1-96 ASCII letters, digits, hyphens or
/// underscores).
#[must_use]
pub fn artifact_id(value: &str) -> bool {
    bounded_identifier(value)
}

/// Whether `value` is a valid artifact operation key (1-128 ASCII letters, digits, hyphens or
/// underscores).
#[must_use]
pub fn artifact_operation_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_ARTIFACT_OPERATION_ID_LEN
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Whether `value` is a safe single-component artifact filename.
#[must_use]
pub fn artifact_file_name(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_ARTIFACT_FILE_NAME_LEN {
        return false;
    }
    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || bytes[bytes.len() - 1] == b'.' {
        return false;
    }
    if value.contains("..") {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// Whether `value` is a 64-character lowercase hexadecimal SHA-256 digest.
#[must_use]
pub fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
