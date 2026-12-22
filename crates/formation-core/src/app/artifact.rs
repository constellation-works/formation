//! Publication of evidence for a specific operation and group revision, backed by the per-home
//! `formation.sqlite3` store and private `groups/<id>/artifacts/` tree.

use cw_base::{Error, Kind};
use formation_store::HomeStore;
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactFileName, ArtifactOperationId, ArtifactRecord, ArtifactSource,
    ArtifactVisibility, GroupSeatState, SaveArtifact,
};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::runtime::Ctx;

static AUTO_OP_SEQ: AtomicU64 = AtomicU64::new(1);

/// How the evidence workflows name themselves when they refuse a group target.
pub(crate) const HOME_GROUP: &str = "artifact commands";

/// Inputs mixed into the auto-generated idempotency key of file-backed evidence.
struct OperationSeed<'a> {
    group: &'a str,
    seat: &'a str,
    generation: u64,
    nanos: i128,
    pid: u32,
    seq: u64,
    label: &'a str,
}

#[derive(Debug, thiserror::Error)]
enum RuleError {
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

pub(crate) fn local_path(ctx: &Ctx<'_>, path: &Path) -> Result<PathBuf, Error> {
    resolve_source_path(path, ctx.cwd)
}

pub(crate) fn save(
    ctx: &Ctx<'_>,
    store: &HomeStore,
    seat: &GroupSeatState,
    revision: u64,
    visibility: ArtifactVisibility,
    source: ArtifactSource<'_>,
) -> Result<ArtifactRecord, Error> {
    let operation_id = operation_id(ctx, seat, revision, source)?;
    let request = request(ctx, seat, revision, visibility, source, &operation_id);
    Ok(store
        .save_artifact_at_revision(&request, revision)?
        .into_record())
}

/// Store handoff evidence unpublished, to be made ready by the write that cites it.
pub(crate) fn stage(
    ctx: &Ctx<'_>,
    store: &HomeStore,
    seat: &GroupSeatState,
    revision: u64,
    source: ArtifactSource<'_>,
) -> Result<ArtifactRecord, Error> {
    let operation_id = operation_id(ctx, seat, revision, source)?;
    let request = request(
        ctx,
        seat,
        revision,
        ArtifactVisibility::Handoff,
        source,
        &operation_id,
    );
    store.stage_artifact_at_revision(&request, revision)
}

pub(crate) fn author(seat: &GroupSeatState) -> ArtifactAuthorRequest<'_> {
    ArtifactAuthorRequest::VerifiedSeat {
        seat_id: &seat.name,
        occupant_generation: seat.generation,
        session_id: seat.session_id.as_ref(),
    }
}

fn request<'a>(
    ctx: &Ctx<'_>,
    seat: &'a GroupSeatState,
    revision: u64,
    visibility: ArtifactVisibility,
    source: ArtifactSource<'a>,
    operation_id: &'a ArtifactOperationId,
) -> SaveArtifact<'a> {
    SaveArtifact {
        group_id: &seat.group_id,
        operation_id,
        source,
        attribution: author(seat),
        visibility,
        task_ref: None,
        group_revision: Some(revision),
        at: (ctx.clock)().unix_timestamp(),
    }
}

fn operation_id(
    ctx: &Ctx<'_>,
    seat: &GroupSeatState,
    revision: u64,
    source: ArtifactSource<'_>,
) -> Result<ArtifactOperationId, Error> {
    match source {
        ArtifactSource::Bytes { bytes, file_name } => {
            content_operation_id(seat, revision, file_name, bytes)
        }
        ArtifactSource::File { .. } => generate_operation_id(&OperationSeed {
            group: seat.group_id.as_str(),
            seat: &seat.name,
            generation: seat.generation,
            nanos: (ctx.clock)().unix_timestamp_nanos(),
            pid: std::process::id(),
            seq: AUTO_OP_SEQ.fetch_add(1, Ordering::Relaxed),
            label: "workflow-evidence",
        }),
        ArtifactSource::RestrictedReference { .. } => {
            Err(RuleError::InvalidInput("workflow evidence requires local bytes").into())
        }
    }
}

fn content_operation_id(
    seat: &GroupSeatState,
    revision: u64,
    file_name: &ArtifactFileName,
    bytes: &[u8],
) -> Result<ArtifactOperationId, Error> {
    let mut hasher = Sha256::new();
    hasher.update(b"workflow-evidence\0");
    hasher.update(seat.name.as_bytes());
    hasher.update(b"\0");
    hasher.update(seat.generation.to_le_bytes());
    hasher.update(revision.to_le_bytes());
    hasher.update(file_name.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(bytes);
    let mut key = String::from("op-");
    for byte in hasher.finalize() {
        let _ = write!(key, "{byte:02x}");
    }
    ArtifactOperationId::try_new(key).map_err(|_| {
        Error::from(RuleError::Corrupt(
            "generated invalid evidence operation id",
        ))
    })
}

/// Validate a local source file path before resolving it against the captured working directory.
///
/// Rejects empty paths, non-UTF-8 paths, NUL bytes, parent-directory traversal (`..`) and paths
/// without a final filename component.
fn resolve_source_path(raw: &Path, cwd: Option<&Path>) -> Result<PathBuf, Error> {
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

/// Derive a unique, valid operation key for file-backed evidence.
fn generate_operation_id(seed: &OperationSeed<'_>) -> Result<ArtifactOperationId, Error> {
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
