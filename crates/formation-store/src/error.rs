//! Owns typed storage failures translated at the store boundary and may import cw-base,
//! cw-fs, cw-sqlite, thiserror and serde_json.

use cw_base::{Error, Kind};
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Failure {
    #[error(transparent)]
    File(#[from] cw_fs::Error),
    #[error(transparent)]
    Database(#[from] cw_sqlite::Error),
    #[error("mail store: {0}")]
    Query(#[from] cw_sqlite::rusqlite::Error),
    #[error("group not found: {}; run `formation group list` to see groups", .0.display())]
    RoomNotFound(PathBuf),
    #[error("the database path must be valid UTF-8")]
    DatabasePath,
    #[error("formation home store not found: {}", .0.display())]
    HomeNotFound(PathBuf),
    #[error("invalid formation home path: {0}")]
    InvalidHomePath(&'static str),
    #[error(
        "home store format version {found} is not supported by this build (expected {supported})"
    )]
    UnsupportedHomeFormat { found: u32, supported: u32 },
    #[error("corrupt home store: {0}")]
    HomeCorrupt(String),
    #[error("cannot create seat folder {}", .0.display())]
    SeatDir(PathBuf, #[source] cw_fs::Error),
    #[error("cannot resolve seat folder {}", .0.display())]
    SeatDirPath(PathBuf, #[source] std::io::Error),
    #[error(
        "seat folder {} has mode {mode:04o} and must be 0700: it is open to other users; \
         set its mode to 0700 (chmod -- 700 '{}') and run `formation mail join` again; \
         the folder and its contents were left as they are",
        path.display(),
        path.to_string_lossy().replace('\'', r"'\''")
    )]
    SeatDirMode { path: PathBuf, mode: u32 },
    #[error("invalid session file: {}", .0.display())]
    InvalidSessionFile(PathBuf),
    #[error("cannot encode audit event: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("cannot encode request: {0}")]
    RequestEncode(#[source] serde_json::Error),
    #[error("cannot encode rule: {0}")]
    RuleEncode(#[source] serde_json::Error),
    #[error("invalid procedure persistence state: {0}")]
    ProcedureState(&'static str),
    #[error(transparent)]
    Scaffold(cw_fs::Error),
    #[error("refusing {}: it {}", .0.display(), .1)]
    ScaffoldRefused(PathBuf, &'static str),
    #[error("request timestamp is outside the supported storage range")]
    RequestTimestamp(#[source] std::num::TryFromIntError),
    #[error("group {0} uses a versioned format; legacy room writes are refused")]
    LegacyWriteFenced(String),
    #[error(
        "this group is closed and read-only; `group show`, `roster show` and `mail log` read it"
    )]
    RoomClosed,
    #[error("cannot initialize a versioned group inside an existing legacy room")]
    LegacyRoomConversionRefused,
    #[error("group format version {found} is not supported by this build (expected {supported})")]
    UnsupportedGroupFormat { found: u32, supported: u32 },
    #[error("no versioned group is initialized in this store")]
    GroupNotFound,
    #[error("group identity conflict: {0}")]
    GroupIdentityConflict(&'static str),
    #[error("opening attempt plan conflict: {0}")]
    GroupPlanConflict(&'static str),
    #[error("stale group revision: expected {expected}, current is {actual}")]
    StaleGroupRevision { expected: u64, actual: u64 },
    #[error("stale handoff revision: expected {expected}, current is {actual}")]
    StaleHandoffRevision { expected: u64, actual: u64 },
    #[error("invalid handoff: {0}")]
    InvalidHandoff(&'static str),
    #[error("invalid group state transition: {0}")]
    GroupState(&'static str),
    #[error("invalid group input: {0}")]
    InvalidGroupInput(&'static str),
    #[error("cannot encode group record: {0}")]
    GroupEncode(#[source] serde_json::Error),
    #[error("corrupt group store: {0}")]
    GroupCorrupt(String),
    #[error("seat `{0}` not found in group")]
    SeatNotFound(String),
    #[error("seat `{0}` is retired and cannot be reused")]
    SeatRetired(String),
    #[error("stale seat generation for `{seat}`: expected {expected}, current is {actual}")]
    StaleSeatGeneration {
        seat: String,
        expected: u64,
        actual: u64,
    },
    #[error("seat `{seat}` is not bound to the supplied session")]
    SeatSessionMismatch { seat: String },
    #[error("cross-group conflict: {0}")]
    CrossGroupConflict(&'static str),
    #[error("stale seat start for `{seat}`: {reason}")]
    StaleSeatStart { seat: String, reason: &'static str },
    #[error("seat `{seat}` has a host request in flight from another run: {detail}")]
    SeatStartInFlight { seat: String, detail: String },
    #[error("session conflict: {0}")]
    StartSessionConflict(&'static str),
    #[error("replacement for seat `{0}` requires a distinct successor session")]
    ReplacementNotDistinct(String),
    #[error("invalid cross-group transfer: {0}")]
    InvalidTransfer(&'static str),
    #[error("cross-group transfer unauthorized: {0}")]
    TransferUnauthorized(String),
    #[error("request `{0}` not found in group")]
    RequestNotFound(String),
    #[error("request conflict: {0}")]
    RequestConflict(&'static str),
    #[error("artifact `{artifact_id}` not found in group `{group_id}`")]
    ArtifactNotFound {
        group_id: String,
        artifact_id: String,
    },
    #[error("invalid artifact input: {0}")]
    ArtifactInvalidInput(&'static str),
    #[error("artifact access unauthorized: {0}")]
    ArtifactUnauthorized(&'static str),
    #[error("artifact conflict: {0}")]
    ArtifactConflict(&'static str),
    #[error("artifact `{artifact_id}` is not ready (status: {status})")]
    ArtifactNotReady { artifact_id: String, status: String },
    #[error("artifact verification failed: {0}")]
    ArtifactVerificationFailed(String),
    #[error("artifact `{0}` is a restricted reference and stores no local bytes")]
    ArtifactRestrictedContent(String),
    #[error("cannot {action} artifact path {}: {source}", path.display())]
    ArtifactFile {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: Box<cw_fs::Error>,
    },
    #[error("cannot encode artifact manifest: {0}")]
    ArtifactEncode(#[source] serde_json::Error),
    #[error("backup conflict: {0}")]
    BackupConflict(&'static str),
    #[error("corrupt home backup: {0}")]
    BackupCorrupt(String),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let (kind, code) = match &error {
            Failure::File(source) => (source.kind(), "mail_file"),
            Failure::Database(source) => (source.kind(), "mail_database"),
            Failure::Query(_) => (Kind::Io, "mail_query"),
            Failure::SeatDir(_, source) => (source.kind(), "seat_dir_unavailable"),
            Failure::SeatDirPath(..) => (Kind::Io, "seat_dir_unavailable"),
            Failure::SeatDirMode { .. } => (Kind::Refused, "seat_dir_unavailable"),
            Failure::RoomNotFound(_) => (Kind::NotFound, "room_not_found"),
            Failure::DatabasePath => (Kind::Refused, "database_path"),
            Failure::HomeNotFound(_) => (Kind::NotFound, "home_not_found"),
            Failure::InvalidHomePath(_) => (Kind::Usage, "invalid_home_path"),
            Failure::UnsupportedHomeFormat { .. } => {
                (Kind::Incompatible, "unsupported_home_format")
            }
            Failure::HomeCorrupt(_) => (Kind::Corrupt, "home_corrupt"),
            Failure::InvalidSessionFile(_) => (Kind::Config, "invalid_session_file"),
            Failure::Encode(_) => (Kind::Internal, "audit_encode"),
            Failure::RequestEncode(_) => (Kind::Internal, "request_encode"),
            Failure::RuleEncode(_) => (Kind::Internal, "rule_encode"),
            Failure::ProcedureState(_) => (Kind::Refused, "procedure_state"),
            Failure::RequestTimestamp(_) => (Kind::Internal, "request_timestamp"),
            Failure::Scaffold(source) => (source.kind(), "init_file"),
            Failure::ScaffoldRefused(..) => (Kind::Refused, "init_conflict"),
            Failure::LegacyWriteFenced(_) => (Kind::Refused, "legacy_write_fenced"),
            Failure::RoomClosed => (Kind::Refused, "room_closed"),
            Failure::LegacyRoomConversionRefused => {
                (Kind::Refused, "legacy_room_conversion_refused")
            }
            Failure::UnsupportedGroupFormat { .. } => {
                (Kind::Incompatible, "unsupported_group_format")
            }
            Failure::GroupNotFound => (Kind::NotFound, "group_not_found"),
            Failure::GroupIdentityConflict(_) => (Kind::Refused, "group_identity_conflict"),
            Failure::GroupPlanConflict(_) => (Kind::Refused, "group_plan_conflict"),
            Failure::StaleGroupRevision { .. } => (Kind::Refused, "stale_group_revision"),
            Failure::StaleHandoffRevision { .. } => (Kind::Refused, "stale_handoff_revision"),
            Failure::InvalidHandoff(_) => (Kind::Refused, "invalid_handoff"),
            Failure::GroupState(_) => (Kind::Refused, "group_state"),
            Failure::InvalidGroupInput(_) => (Kind::Usage, "invalid_group_input"),
            Failure::GroupEncode(_) => (Kind::Internal, "group_encode"),
            Failure::GroupCorrupt(_) => (Kind::Corrupt, "group_corrupt"),
            Failure::SeatNotFound(_) => (Kind::NotFound, "seat_not_found"),
            Failure::SeatRetired(_) => (Kind::Refused, "seat_retired"),
            Failure::StaleSeatGeneration { .. } => (Kind::Refused, "stale_seat_generation"),
            Failure::SeatSessionMismatch { .. } => (Kind::Refused, "seat_session_mismatch"),
            Failure::CrossGroupConflict(_) => (Kind::Refused, "cross_group_conflict"),
            Failure::StaleSeatStart { .. } => (Kind::Refused, "stale_seat_start"),
            Failure::SeatStartInFlight { .. } => (Kind::Busy, "start_in_flight"),
            Failure::StartSessionConflict(_) => (Kind::Refused, "session_conflict"),
            Failure::ReplacementNotDistinct(_) => (Kind::Refused, "replacement_not_distinct"),
            Failure::InvalidTransfer(_) => (Kind::Usage, "invalid_transfer"),
            Failure::TransferUnauthorized(_) => (Kind::Refused, "transfer_unauthorized"),
            Failure::RequestNotFound(_) => (Kind::NotFound, "request_not_found"),
            Failure::RequestConflict(_) => (Kind::Refused, "request_conflict"),
            Failure::ArtifactNotFound { .. } => (Kind::NotFound, "artifact_not_found"),
            Failure::ArtifactInvalidInput(_) => (Kind::Usage, "invalid_artifact_input"),
            Failure::ArtifactUnauthorized(_) => (Kind::Refused, "artifact_unauthorized"),
            Failure::ArtifactConflict(_) => (Kind::Refused, "artifact_conflict"),
            Failure::ArtifactNotReady { .. } => (Kind::Refused, "artifact_not_ready"),
            Failure::ArtifactVerificationFailed(_) => {
                (Kind::Corrupt, "artifact_verification_failed")
            }
            Failure::ArtifactRestrictedContent(_) => (Kind::Refused, "artifact_restricted_content"),
            Failure::ArtifactFile { source, .. } => (source.kind(), "artifact_file"),
            Failure::ArtifactEncode(_) => (Kind::Internal, "artifact_encode"),
            Failure::BackupConflict(_) => (Kind::Refused, "backup_conflict"),
            Failure::BackupCorrupt(_) => (Kind::Corrupt, "backup_corrupt"),
        };
        Self::new(kind, code, error)
    }
}

pub(crate) fn sql(error: cw_sqlite::rusqlite::Error) -> Error {
    Failure::from(error).into()
}

pub(crate) fn rule_encode(error: serde_json::Error) -> Error {
    Failure::RuleEncode(error).into()
}

pub(crate) fn procedure_state(message: &'static str) -> Error {
    Failure::ProcedureState(message).into()
}

pub(crate) fn group_encode(error: serde_json::Error) -> Error {
    Failure::GroupEncode(error).into()
}
