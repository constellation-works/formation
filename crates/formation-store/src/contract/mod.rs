//! Owns Formation record shapes and may import only std, serde, serde_json and time.

mod artifact;
mod audit;
mod card;
pub mod duty;
mod grant;
mod group;
pub mod handoff;
mod home;
mod message;
pub mod redaction;
mod request;
pub mod roster;
mod rule;
mod watch;

use serde::{Deserialize, Deserializer, Serialize};
use std::fmt;

pub use artifact::{
    ARTIFACT_BACKUP_MANIFEST_VERSION, ArtifactAccess, ArtifactAttribution, ArtifactAuthorRequest,
    ArtifactFileName, ArtifactId, ArtifactOperationId, ArtifactRecord, ArtifactSource,
    ArtifactStatus, ArtifactVerification, ArtifactVisibility, BackupArtifactEntry, BackupFileEntry,
    DEFAULT_MAX_ARTIFACT_BYTES, HomeBackupManifest, HomeRestoreReport, InvalidArtifactFileName,
    InvalidArtifactId, InvalidArtifactOperationId, MAX_ARTIFACT_FILE_NAME_LEN,
    MAX_ARTIFACT_OPERATION_ID_LEN, SaveArtifact, SaveArtifactOutcome, artifact_file_name,
    artifact_id, artifact_operation_id, is_valid_sha256_hex,
};
pub use audit::{AuditEvent, AuditInput, AuditStatus};
pub use card::{CardLine, FiledCard};
pub use grant::{
    GrantEffect, GrantLifetime, GrantOrigin, GrantRecord, GrantTargetKind, HouseClass, NewGrant,
    RevokeStatus,
};
pub use group::{
    CloseGroup, GROUP_FORMAT_VERSION, GroupChange, GroupChangeKind, GroupCloseKind, GroupClosure,
    GroupId, GroupIdOrigin, GroupIdentityRequest, GroupLifecycle, GroupLifecycleState, GroupRecord,
    GroupSuspension, GroupTransition, GroupUpdate, InvalidGroupId, InvalidOpeningAttempt,
    LEGACY_ROOM_FORMAT_VERSION, MAX_OPENING_ATTEMPT_LEN, OpenGroup, OpenGroupOutcome,
    OpeningAttempt, group_id, opening_attempt,
};
pub use home::{
    BeginSeatStart, CloseGroupMaintenance, CloseGroupOutcome, ConfirmSeatStart, GroupPlanRecord,
    GroupSeatState, GroupUnitPrivateRecord, GroupUnitRecord, GroupUse, HOME_DB_FILENAME,
    HOME_FORMAT_VERSION, HomeStoreInfo, HomeWalFileBytes, NewGroupUnit, NewGroupUnitPrivate,
    NewSeatStart, OpeningAttemptRecord, PinnedDuty, PrivateStatus, RetireGroupUnit, SeatBindResult,
    SeatHistoryEntry, SeatHistoryEvent, SeatStart, SeatStartState, StageOpening, TitleState,
    UpdateGroupUnit, UpdateGroupUnitPrivate, WalCheckpointFrames, WalCheckpointMode,
    WalMaintenanceOutcome, WalMaintenanceReport,
};
pub use message::{
    DeliveryState, LogMessage, Mailbox, Message, SentMessage, ThreadLink, Undelivered, rfc3339,
};
pub use request::{
    Request, RequestAdvice, RequestOption, RequestSettlement, RequestState, WorkspaceAuthority,
};
pub use roster::GENERAL;
pub use rule::{HouseSubject, NewRule, RuleLifetime, RuleOrigin, RuleRecord};
pub use watch::{
    NewWatch, WatchEntry, WatchHandover, WatchLeaseStatus, WatchParticipant, WatchRole, WatchState,
};

/// The reserved seat of the operator in legacy rooms, present in every room and joined by no
/// session.
pub const ADMIRAL: &str = "admiral";

/// Longest identifier, in bytes, that [`bounded_identifier`] accepts.
pub const MAX_IDENTIFIER_LEN: usize = 96;

/// Provider observed in a host hook for a session binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookProvider {
    /// Claude Code.
    Claude,
    /// Codex.
    Codex,
    /// Antigravity IDE, app or CLI.
    Antigravity,
}

impl HookProvider {
    /// Stable wire token for this provider.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }
}

/// Invalid caller session identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidSessionId;

impl fmt::Display for InvalidSessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid session id (use 1-128 ASCII letters, digits or hyphens)")
    }
}

impl std::error::Error for InvalidSessionId {}

/// Validated caller session identifier safe to use as a filename.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct SessionId(String);

impl SessionId {
    /// Validate and construct a session identifier.
    ///
    /// # Errors
    /// Returns [`InvalidSessionId`] when the value is not 1 to 128 ASCII letters, digits or
    /// hyphens.
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidSessionId> {
        let value = value.into();
        if session_id(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidSessionId)
        }
    }

    /// Borrow the validated session identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for SessionId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::try_new(raw).map_err(serde::de::Error::custom)
    }
}

/// Whether a name is an ASCII seat or workspace identifier.
pub fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Whether a name is an [`identifier`] of at most [`MAX_IDENTIFIER_LEN`] bytes.
pub fn bounded_identifier(name: &str) -> bool {
    name.len() <= MAX_IDENTIFIER_LEN && identifier(name)
}

/// Whether a value is 1 to 128 ASCII letters, digits or hyphens.
pub fn session_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}
