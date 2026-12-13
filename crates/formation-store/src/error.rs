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
    #[error("room not found: {}; run `formation mail join` first", .0.display())]
    RoomNotFound(PathBuf),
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
    #[error("cannot encode procedure record: {0}")]
    ProcedureEncode(#[source] serde_json::Error),
    #[error("invalid procedure persistence state: {0}")]
    ProcedureState(&'static str),
    #[error(transparent)]
    Scaffold(cw_fs::Error),
    #[error("refusing {}: it {}", .0.display(), .1)]
    ScaffoldRefused(PathBuf, &'static str),
    #[error("request timestamp is outside the supported storage range")]
    RequestTimestamp(#[source] std::num::TryFromIntError),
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
            Failure::InvalidSessionFile(_) => (Kind::Config, "invalid_session_file"),
            Failure::Encode(_) => (Kind::Internal, "audit_encode"),
            Failure::RequestEncode(_) => (Kind::Internal, "request_encode"),
            Failure::RuleEncode(_) => (Kind::Internal, "rule_encode"),
            Failure::ProcedureEncode(_) => (Kind::Internal, "procedure_encode"),
            Failure::ProcedureState(_) => (Kind::Refused, "procedure_state"),
            Failure::RequestTimestamp(_) => (Kind::Internal, "request_timestamp"),
            Failure::Scaffold(source) => (source.kind(), "init_file"),
            Failure::ScaffoldRefused(..) => (Kind::Refused, "init_conflict"),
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

pub(crate) fn procedure_encode(error: serde_json::Error) -> Error {
    Failure::ProcedureEncode(error).into()
}

pub(crate) fn procedure_state(message: &'static str) -> Error {
    Failure::ProcedureState(message).into()
}
