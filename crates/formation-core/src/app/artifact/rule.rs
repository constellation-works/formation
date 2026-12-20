//! Pure validation, path checks, redaction and view projection rules for shift artifacts.

use cw_base::{Error, Kind};
use formation_store::contract::{
    ArtifactAttribution, ArtifactFileName, ArtifactOperationId, ArtifactRecord, ArtifactStatus,
    ArtifactVisibility, is_valid_sha256_hex, rfc3339,
};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use super::{ArtifactCitation, ArtifactOrigin, ArtifactView};

/// Placeholder emitted in place of every restricted external store reference.
pub(crate) const REDACTED_REF: &str = "[redacted]";

/// Inputs mixed into an auto-generated idempotency key when `--operation-id` is omitted.
pub(crate) struct OperationSeed<'a> {
    pub(crate) group: &'a str,
    pub(crate) seat: &'a str,
    pub(crate) generation: u64,
    pub(crate) nanos: i128,
    pub(crate) pid: u32,
    pub(crate) seq: u64,
    pub(crate) label: &'a str,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RuleError {
    #[error("invalid artifact input: {0}")]
    InvalidInput(&'static str),
    #[error("corrupt artifact metadata: {0}")]
    Corrupt(&'static str),
}

impl From<RuleError> for Error {
    fn from(error: RuleError) -> Self {
        let (kind, code) = match &error {
            RuleError::InvalidInput(_) => (Kind::Usage, "invalid_artifact_input"),
            RuleError::Corrupt(_) => (Kind::Corrupt, "home_corrupt"),
        };
        Self::new(kind, code, error)
    }
}

/// Validate a local source file path before resolving it against the captured working directory.
///
/// Rejects empty paths, non-UTF-8 paths, NUL bytes, parent-directory traversal (`..`) and paths
/// without a final filename component.
pub(crate) fn resolve_source_path(raw: &Path, cwd: Option<&Path>) -> Result<PathBuf, Error> {
    if raw.as_os_str().is_empty() {
        return Err(RuleError::InvalidInput("source path must not be empty").into());
    }
    let Some(text) = raw.to_str() else {
        return Err(RuleError::InvalidInput("source path must be valid UTF-8").into());
    };
    if text.bytes().any(|byte| byte == 0) {
        return Err(RuleError::InvalidInput("source path must not contain NUL bytes").into());
    }
    if raw
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(RuleError::InvalidInput(
            "source path must not contain parent directory traversal",
        )
        .into());
    }
    if raw.file_name().is_none() {
        return Err(RuleError::InvalidInput("source path must name a file").into());
    }
    if raw.is_absolute() {
        return Ok(raw.to_path_buf());
    }
    let mut cleaned = PathBuf::new();
    for component in raw.components() {
        if !matches!(component, Component::CurDir) {
            cleaned.push(component.as_os_str());
        }
    }
    if cleaned.as_os_str().is_empty() {
        return Err(RuleError::InvalidInput("source path must name a file").into());
    }
    Ok(match cwd {
        Some(base) => base.join(cleaned),
        None => cleaned,
    })
}

/// Resolve and validate the visibility policy for a local file or restricted external reference.
pub(crate) fn resolve_visibility(
    is_restricted_ref: bool,
    requested: Option<ArtifactVisibility>,
) -> Result<ArtifactVisibility, Error> {
    match (is_restricted_ref, requested) {
        (false, None) => Ok(ArtifactVisibility::GroupPrivate),
        (false, Some(vis @ (ArtifactVisibility::GroupPrivate | ArtifactVisibility::Handoff))) => {
            Ok(vis)
        }
        (false, Some(ArtifactVisibility::RestrictedReference)) => Err(RuleError::InvalidInput(
            "restricted_reference visibility requires --restricted-ref instead of a local file",
        )
        .into()),
        (true, None | Some(ArtifactVisibility::RestrictedReference)) => {
            Ok(ArtifactVisibility::RestrictedReference)
        }
        (true, Some(ArtifactVisibility::GroupPrivate | ArtifactVisibility::Handoff)) => Err(
            RuleError::InvalidInput("--restricted-ref requires restricted-reference visibility")
                .into(),
        ),
    }
}

/// Parse an optional safe artifact filename.
pub(crate) fn parse_optional_file_name(
    raw: Option<&str>,
) -> Result<Option<ArtifactFileName>, Error> {
    raw.map(|name| {
        ArtifactFileName::try_new(name).map_err(|_| {
            Error::from(RuleError::InvalidInput(
                "file name must be 1-128 ASCII letters, digits, dots, hyphens or underscores, \
                 starting with a letter or digit, with no `..` or trailing dot",
            ))
        })
    })
    .transpose()
}

/// Validate optional restricted-reference SHA-256 hex digest before opening storage.
pub(crate) fn validate_optional_sha256(digest: Option<&str>) -> Result<(), Error> {
    if let Some(value) = digest
        && !is_valid_sha256_hex(value)
    {
        return Err(
            RuleError::InvalidInput("sha256 must be 64 lowercase hexadecimal characters").into(),
        );
    }
    Ok(())
}

/// Derive a unique, valid operation key when the caller did not supply `--operation-id`.
pub(crate) fn generate_operation_id(
    seed: &OperationSeed<'_>,
) -> Result<ArtifactOperationId, Error> {
    let mut hasher = Sha256::new();
    hasher.update(seed.group.as_bytes());
    hasher.update(b"\0");
    hasher.update(seed.seat.as_bytes());
    hasher.update(b"\0");
    hasher.update(seed.generation.to_le_bytes());
    hasher.update(seed.nanos.to_le_bytes());
    hasher.update(seed.pid.to_le_bytes());
    hasher.update(seed.seq.to_le_bytes());
    hasher.update(b"\0");
    hasher.update(seed.label.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        let _ = write!(hex, "{byte:02x}");
    }
    ArtifactOperationId::try_new(format!("op-{hex}"))
        .map_err(|_| Error::from(RuleError::Corrupt("generated invalid operation id")))
}

/// Build a portable machine-readable citation for handoffs and exports.
///
/// Never inlines private file bytes and always redacts restricted external references.
pub(crate) fn citation(record: &ArtifactRecord) -> ArtifactCitation {
    let restricted = record.visibility == ArtifactVisibility::RestrictedReference;
    let redacted = restricted || record.opaque_ref.is_some();
    ArtifactCitation {
        group: record.group_id.as_str().to_owned(),
        artifact_id: record.artifact_id.as_str().to_owned(),
        file_name: record.file_name.as_str().to_owned(),
        visibility: record.visibility,
        restricted,
        redacted,
        opaque_ref: redacted.then(|| REDACTED_REF.to_owned()),
        byte_size: record.byte_size,
        sha256: record.sha256.clone(),
        content_inlined: false,
    }
}

/// Project immutable originating seat or historical import metadata without filesystem access.
pub(crate) fn origin(attribution: &ArtifactAttribution) -> ArtifactOrigin {
    match attribution {
        ArtifactAttribution::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id,
        } => ArtifactOrigin::VerifiedSeat {
            seat_id: seat_id.clone(),
            occupant_generation: *occupant_generation,
            session_id: session_id.as_ref().map(|id| id.as_str().to_owned()),
        },
        ArtifactAttribution::HistoricalImport {
            source_room,
            source_path,
            source_seat,
        } => ArtifactOrigin::HistoricalImport {
            source_room: source_room.clone(),
            source_path: source_path.clone(),
            source_seat: source_seat.clone(),
        },
    }
}

/// Project a stored artifact record into a summary view that never inlines raw content and
/// always redacts restricted external references.
pub(crate) fn view(record: &ArtifactRecord) -> Result<ArtifactView, Error> {
    let created_at = rfc3339(record.created_at)
        .ok_or_else(|| Error::from(RuleError::Corrupt("artifact created_at out of range")))?;
    let published_at = record
        .published_at
        .map(|ts| {
            rfc3339(ts).ok_or_else(|| {
                Error::from(RuleError::Corrupt("artifact published_at out of range"))
            })
        })
        .transpose()?;
    let reference = citation(record);
    Ok(ArtifactView {
        group: record.group_id.as_str().to_owned(),
        artifact_id: record.artifact_id.as_str().to_owned(),
        operation_id: record.operation_id.as_str().to_owned(),
        status: record.status,
        file_name: record.file_name.as_str().to_owned(),
        original_name: record.original_name.clone(),
        author: record.author().map(str::to_owned),
        attribution: origin(&record.attribution),
        visibility: record.visibility,
        restricted: reference.restricted,
        redacted: reference.redacted,
        opaque_ref: reference.opaque_ref.clone(),
        byte_size: record.byte_size,
        sha256: record.sha256.clone(),
        task_ref: record.task_ref.clone(),
        group_revision: record.group_revision,
        created_at,
        published_at,
        last_error: record.last_error.clone(),
        content_inlined: false,
        reference,
        grants_authority: false,
        grants_routes: false,
    })
}

/// Whether `record` matches optional status and visibility list filters.
pub(crate) fn matches_filters(
    record: &ArtifactRecord,
    status: Option<ArtifactStatus>,
    visibility: Option<ArtifactVisibility>,
) -> bool {
    status.is_none_or(|wanted| record.status == wanted)
        && visibility.is_none_or(|wanted| record.visibility == wanted)
}
