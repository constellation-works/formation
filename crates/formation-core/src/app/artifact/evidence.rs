//! Publication of evidence for a specific operation and group revision.

use cw_base::Error;
use formation_store::HomeStore;
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactFileName, ArtifactOperationId, ArtifactRecord, ArtifactSource,
    ArtifactVisibility, GroupSeatState, SaveArtifact,
};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::{AUTO_OP_SEQ, rule};
use crate::runtime::Ctx;

pub(crate) fn local_path(ctx: &Ctx<'_>, path: &Path) -> Result<PathBuf, Error> {
    rule::resolve_source_path(path, ctx.cwd)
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
        ArtifactSource::File { .. } => rule::generate_operation_id(&rule::OperationSeed {
            group: seat.group_id.as_str(),
            seat: &seat.name,
            generation: seat.generation,
            nanos: (ctx.clock)().unix_timestamp_nanos(),
            pid: std::process::id(),
            seq: AUTO_OP_SEQ.fetch_add(1, Ordering::Relaxed),
            label: "workflow-evidence",
        }),
        ArtifactSource::RestrictedReference { .. } => {
            Err(rule::RuleError::InvalidInput("workflow evidence requires local bytes").into())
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
        Error::from(rule::RuleError::Corrupt(
            "generated invalid evidence operation id",
        ))
    })
}
