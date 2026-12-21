//! Durable verification artifact workflows (`artifact add`, `list`, `show --verify`) backed by
//! the per-home `formation.sqlite3` store and private `groups/<id>/artifacts/` tree.

pub(crate) mod evidence;
mod rule;

use cw_base::{Error, Kind};
use formation_store::contract::{
    ADMIRAL, ArtifactAccess, ArtifactAuthorRequest, ArtifactId, ArtifactOperationId,
    ArtifactSource, AuditEvent, AuditInput, AuditStatus, GENERAL, GroupLifecycle, SaveArtifact,
    SaveArtifactOutcome, bounded_identifier,
};
use formation_store::{GroupId, HomeSnapshot, HomeStore, SessionId};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use time::OffsetDateTime;

use crate::Env;
use crate::composition::{self, ReadTarget};
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

pub use formation_store::contract::{ArtifactStatus, ArtifactVisibility};

static AUTO_OP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Source payload passed to `artifact add`.
pub enum AddSource {
    /// Regular local file copied privately without deleting or modifying the original.
    File {
        /// Path to the regular source file.
        path: PathBuf,
        /// Optional explicit safe stored filename.
        file_name: Option<String>,
    },
    /// Opaque external reference to restricted material held outside Formation.
    RestrictedReference {
        /// Non-empty opaque identifier in the external store (redacted in all outputs).
        opaque_ref: String,
        /// Safe display/reference filename stored in metadata.
        file_name: String,
        /// Original source label stored in metadata (defaults to `file_name`).
        original_name: Option<String>,
        /// Optional known byte size of the external material.
        byte_size: Option<u64>,
        /// Optional known lowercase hex SHA-256 digest of the external material.
        sha256: Option<String>,
    },
}

/// Request to persist one durable verification artifact or restricted external reference.
pub struct AddRequest {
    /// Local regular file or restricted external reference to record.
    pub source: AddSource,
    /// Optional visibility policy (defaults to `group_private` for files and
    /// `restricted_reference` for `--restricted-ref`).
    pub visibility: Option<ArtifactVisibility>,
    /// Optional caller idempotency key; reused on retry to reconcile an intent.
    pub operation_id: Option<String>,
    /// Optional linked task reference.
    pub task_ref: Option<String>,
    /// Optional linked group revision.
    pub group_revision: Option<u64>,
    /// Explicit `--as <seat>` identity for headless sessionless seats.
    pub as_seat: Option<String>,
}

/// Request to list visible artifacts or export portable references in a group.
pub struct ListRequest {
    /// Optional status filter (`ready`, `pending`, or `failed`).
    pub status: Option<ArtifactStatus>,
    /// Optional visibility filter (`group_private`, `handoff`, or `restricted_reference`).
    pub visibility: Option<ArtifactVisibility>,
    /// Emit only portable machine-readable citations for ready visible artifacts.
    pub export_refs: bool,
    /// Cite handoff artifacts from a prior group as an active seat in a successor group.
    pub successor: bool,
    /// Explicit `--as <seat>` identity for headless sessionless seats.
    pub as_seat: Option<String>,
}

/// Request to inspect or verify one artifact by immutable ID.
pub struct ShowRequest {
    /// Immutable artifact identifier.
    pub artifact_id: String,
    /// Verify readiness, private directory/file permissions, byte count and SHA-256 on disk.
    pub verify: bool,
    /// Cite a handoff artifact from a prior group as an active seat in a successor group.
    pub successor: bool,
    /// Explicit `--as <seat>` identity for headless sessionless seats.
    pub as_seat: Option<String>,
}

/// Artifact subcommand routed through [`exec`].
pub enum Command {
    /// Save a regular file or restricted reference into a group's durable artifact ledger.
    Add(AddRequest),
    /// List artifacts or export portable references in a group.
    List(ListRequest),
    /// Show metadata, originating seat attribution and optional verification for one artifact.
    Show(ShowRequest),
}

/// Portable, machine-readable artifact citation suitable for handoffs and exports.
///
/// Never inlines private file content and always redacts restricted external references.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactCitation {
    /// Originating group identifier.
    pub group: String,
    /// Immutable artifact identifier.
    pub artifact_id: String,
    /// Safe single-component filename stored in metadata.
    pub file_name: String,
    /// Visibility policy (`group_private`, `handoff`, or `restricted_reference`).
    pub visibility: ArtifactVisibility,
    /// Whether this artifact is a restricted external reference with no local bytes.
    pub restricted: bool,
    /// Whether an external reference was redacted from this output.
    pub redacted: bool,
    /// Redacted placeholder (`"[redacted]"`) for restricted references, or `None` for local files.
    pub opaque_ref: Option<String>,
    /// Verified byte count, if known.
    pub byte_size: Option<u64>,
    /// Verified lowercase hex SHA-256 digest, if known.
    pub sha256: Option<String>,
    /// Raw file bytes are never inlined in summaries or exports (always `false`).
    pub content_inlined: bool,
}

/// Immutable originating attribution read from `formation.sqlite3` without seat filesystem access.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtifactOrigin {
    /// Verified active seat occupant at save time.
    VerifiedSeat {
        /// Originating seat identifier within `group`.
        seat_id: String,
        /// Monotonic occupant generation verified when saving the artifact.
        occupant_generation: u64,
        /// Verified host session bound to the seat at save time, if any.
        session_id: Option<String>,
    },
    /// Historical room import provenance without inventing unavailable live identities.
    HistoricalImport {
        /// Legacy room identifier.
        source_room: String,
        /// Safe relative path inside the historical source.
        source_path: String,
        /// Originating seat name recorded in the legacy source, if known.
        source_seat: Option<String>,
    },
}

/// Machine-readable summary and metadata of one artifact (never inlines raw file bytes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactView {
    /// Originating group identifier.
    pub group: String,
    /// Immutable artifact identifier.
    pub artifact_id: String,
    /// Idempotency key that created or reconciled this artifact.
    pub operation_id: String,
    /// Persistence lifecycle status (`pending`, `ready`, or `failed`).
    pub status: ArtifactStatus,
    /// Safe filename under `groups/<group>/artifacts/<artifact_id>/`.
    pub file_name: String,
    /// Original source filename recorded at save time.
    pub original_name: String,
    /// Verified seat author for live artifacts, or `None` for historical imports.
    pub author: Option<String>,
    /// Immutable originating seat metadata or historical import provenance.
    pub attribution: ArtifactOrigin,
    /// Visibility policy (`group_private`, `handoff`, or `restricted_reference`).
    pub visibility: ArtifactVisibility,
    /// Whether this artifact is a restricted external reference storing no local bytes.
    pub restricted: bool,
    /// Whether the external reference is redacted from this view.
    pub redacted: bool,
    /// Redacted placeholder (`"[redacted]"`) for restricted references, or `None`.
    pub opaque_ref: Option<String>,
    /// Recorded byte count, if known.
    pub byte_size: Option<u64>,
    /// Recorded lowercase hex SHA-256 digest, if known.
    pub sha256: Option<String>,
    /// Optional linked task reference.
    pub task_ref: Option<String>,
    /// Optional linked group revision.
    pub group_revision: Option<u64>,
    /// RFC 3339 timestamp when the intent was first recorded.
    pub created_at: String,
    /// RFC 3339 timestamp when the artifact passed publication verification, if ready.
    pub published_at: Option<String>,
    /// Last staging or verification failure when status is `failed`.
    pub last_error: Option<String>,
    /// Raw file bytes are never inlined in summaries or exports (always `false`).
    pub content_inlined: bool,
    /// Portable machine-readable citation for handoffs and exports.
    pub reference: ArtifactCitation,
    /// Reading or saving artifacts never grants authority (always `false`).
    pub grants_authority: bool,
    /// Reading or saving artifacts never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Result of `artifact add`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactAdded {
    /// `"created"` on first publication or `"reconciled"` on matching retry.
    pub action: &'static str,
    /// Committed artifact metadata and portable citation.
    #[serde(flatten)]
    pub artifact: ArtifactView,
}

/// Result of `artifact list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactListing {
    /// Target group identifier.
    pub group: String,
    /// Optional status filter applied.
    pub status_filter: Option<ArtifactStatus>,
    /// Optional visibility filter applied.
    pub visibility_filter: Option<ArtifactVisibility>,
    /// Whether this listing was scoped to successor-group handoff citations.
    pub successor_scope: bool,
    /// Matching visible artifacts in creation order.
    pub artifacts: Vec<ArtifactView>,
    /// Portable machine-readable references for all ready artifacts in this listing.
    pub references: Vec<ArtifactCitation>,
    /// Raw file bytes are never inlined (always `false`).
    pub content_inlined: bool,
    /// Listing artifacts never grants authority (always `false`).
    pub grants_authority: bool,
    /// Listing artifacts never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Result of `artifact list --export-refs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactExport {
    /// Originating group identifier.
    pub group: String,
    /// Whether this export was scoped to successor-group handoff citations.
    pub successor_scope: bool,
    /// Portable machine-readable citations for ready visible artifacts (restricted refs redacted).
    pub references: Vec<ArtifactCitation>,
    /// Raw file bytes are never inlined (always `false`).
    pub content_inlined: bool,
    /// Exporting references never grants authority (always `false`).
    pub grants_authority: bool,
    /// Exporting references never grants routes (always `false`).
    pub grants_routes: bool,
}

/// Result of `artifact show` (with or without `--verify`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ArtifactDetail {
    /// Whether `--verify` read back and verified local file bytes on disk.
    ///
    /// Always `false` for restricted external references, whose readiness and recorded metadata
    /// are checked without reading or verifying external bytes.
    pub verified: bool,
    /// Verified byte count read back from disk when `verified` is `true`.
    pub verified_byte_size: Option<u64>,
    /// Verified lowercase hex SHA-256 read back from disk when `verified` is `true`.
    pub verified_sha256: Option<String>,
    /// Whether this read used successor-group citation scope.
    pub successor_scope: bool,
    /// Artifact metadata, originating seat attribution and portable citation.
    #[serde(flatten)]
    pub artifact: ArtifactView,
}

/// Outcome returned by [`exec`].
pub enum Outcome {
    /// Artifact persisted or reconciled by `artifact add`.
    Added(ArtifactAdded),
    /// Artifacts listed by `artifact list`.
    Listed(ArtifactListing),
    /// Portable references exported by `artifact list --export-refs`.
    Exported(ArtifactExport),
    /// One artifact inspected or verified by `artifact show`.
    Shown(ArtifactDetail),
}

struct ArtifactApp;

impl App for ArtifactApp {
    type Command = Command;

    type Outcome = Outcome;

    fn room_access(_: &Command) -> RoomAccess<'_> {
        RoomAccess::None
    }

    fn audit(_: &Command) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command) -> Result<Outcome, Error> {
        match cmd {
            Command::Add(request) => add(ctx, request).map(Outcome::Added),
            Command::List(request) => list(ctx, request),
            Command::Show(request) => show(ctx, request).map(Outcome::Shown),
        }
    }
}

/// Resolved seat identity verified against `formation.sqlite3` for writes.
struct VerifiedWriter {
    seat_id: String,
    occupant_generation: u64,
    session_id: Option<SessionId>,
}

enum ValidatedSource {
    File {
        path: PathBuf,
        file_name: Option<formation_store::contract::ArtifactFileName>,
        label: String,
    },
    Restricted {
        opaque_ref: String,
        file_name: formation_store::contract::ArtifactFileName,
        original_name: String,
        byte_size: Option<u64>,
        sha256: Option<String>,
    },
}

/// Owned access scope resolved from the verified session or operator identity before reads.
enum OwnedReadAccess {
    VerifiedSeat {
        group_id: GroupId,
        seat_id: String,
        occupant_generation: u64,
        session_id: Option<SessionId>,
    },
    SuccessorGroup {
        successor_group_id: GroupId,
        seat_id: String,
        occupant_generation: u64,
        session_id: Option<SessionId>,
    },
    Operator,
}

impl OwnedReadAccess {
    fn as_store_access(&self) -> ArtifactAccess<'_> {
        match self {
            Self::VerifiedSeat {
                group_id,
                seat_id,
                occupant_generation,
                session_id,
            } => ArtifactAccess::VerifiedSeat {
                group_id,
                seat_id,
                occupant_generation: *occupant_generation,
                session_id: session_id.as_ref(),
            },
            Self::SuccessorGroup {
                successor_group_id,
                seat_id,
                occupant_generation,
                session_id,
            } => ArtifactAccess::SuccessorGroup {
                successor_group_id,
                seat_id,
                occupant_generation: *occupant_generation,
                session_id: session_id.as_ref(),
            },
            Self::Operator => ArtifactAccess::Operator,
        }
    }
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{1}")]
    Usage(&'static str, String),
    #[error("{1}")]
    Refused(&'static str, String),
    #[error("group `{0}` not found")]
    GroupNotFound(String),
    #[error("seat `{0}` not found in group")]
    SeatNotFound(String),
    #[error("artifact `{artifact_id}` not found in group `{group_id}`")]
    ArtifactNotFound {
        group_id: String,
        artifact_id: String,
    },
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let (kind, code) = match &error {
            Failure::Usage(code, _) => (Kind::Usage, *code),
            Failure::Refused(code, _) => (Kind::Refused, *code),
            Failure::GroupNotFound(_) => (Kind::NotFound, "group_not_found"),
            Failure::SeatNotFound(_) => (Kind::NotFound, "seat_not_found"),
            Failure::ArtifactNotFound { .. } => (Kind::NotFound, "artifact_not_found"),
        };
        Self::new(kind, code, error)
    }
}

/// Run an artifact command through the shared Formation runtime.
pub fn exec<R>(env: &Env, cmd: Command, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<ArtifactApp, R>(env, cmd, finish)
}

fn add(ctx: &Ctx<'_>, request: AddRequest) -> Result<ArtifactAdded, Error> {
    let start = Instant::now();
    let is_restricted = matches!(request.source, AddSource::RestrictedReference { .. });
    let visibility = rule::resolve_visibility(is_restricted, request.visibility)?;
    let explicit_op_id = request
        .operation_id
        .as_deref()
        .map(|raw| {
            ArtifactOperationId::try_new(raw).map_err(|error| {
                Error::from(Failure::Usage("invalid_artifact_input", error.to_string()))
            })
        })
        .transpose()?;

    let validated = match request.source {
        AddSource::File { path, file_name } => {
            let resolved = rule::resolve_source_path(&path, ctx.cwd)?;
            let parsed_name = rule::parse_optional_file_name(file_name.as_deref())?;
            let label = parsed_name
                .as_ref()
                .map(|name| name.as_str().to_owned())
                .unwrap_or_else(|| {
                    resolved
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            ValidatedSource::File {
                path: resolved,
                file_name: parsed_name,
                label,
            }
        }
        AddSource::RestrictedReference {
            opaque_ref,
            file_name,
            original_name,
            byte_size,
            sha256,
        } => {
            let parsed_name =
                rule::parse_optional_file_name(Some(&file_name))?.ok_or_else(|| {
                    Failure::Usage(
                        "invalid_artifact_input",
                        "--name is required for --restricted-ref".to_owned(),
                    )
                })?;
            rule::validate_optional_sha256(sha256.as_deref())?;
            let orig = original_name.unwrap_or_else(|| parsed_name.as_str().to_owned());
            ValidatedSource::Restricted {
                opaque_ref,
                file_name: parsed_name,
                original_name: orig,
                byte_size,
                sha256,
            }
        }
    };

    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let snapshot = store.read_compat()?;
    let writer = resolve_write_author(
        &snapshot,
        &group_id,
        session.as_ref(),
        request.as_seat.as_deref(),
    )?;
    drop(snapshot);

    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let label = match &validated {
        ValidatedSource::File { label, .. } => label.as_str(),
        ValidatedSource::Restricted { file_name, .. } => file_name.as_str(),
    };
    let op_id = match explicit_op_id {
        Some(op_id) => op_id,
        None => rule::generate_operation_id(&rule::OperationSeed {
            group: group_id.as_str(),
            seat: &writer.seat_id,
            generation: writer.occupant_generation,
            nanos: now.unix_timestamp_nanos(),
            pid: std::process::id(),
            seq: AUTO_OP_SEQ.fetch_add(1, Ordering::Relaxed),
            label,
        })?,
    };

    let source = match &validated {
        ValidatedSource::File {
            path, file_name, ..
        } => ArtifactSource::File {
            path,
            file_name: file_name.as_ref(),
            max_bytes: None,
        },
        ValidatedSource::Restricted {
            opaque_ref,
            file_name,
            original_name,
            byte_size,
            sha256,
        } => ArtifactSource::RestrictedReference {
            opaque_ref,
            file_name,
            original_name,
            byte_size: *byte_size,
            sha256: sha256.as_deref(),
        },
    };
    let save_request = SaveArtifact {
        group_id: &group_id,
        operation_id: &op_id,
        source,
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: &writer.seat_id,
            occupant_generation: writer.occupant_generation,
            session_id: writer.session_id.as_ref(),
        },
        visibility,
        task_ref: request.task_ref.as_deref(),
        group_revision: request.group_revision,
        at,
    };

    let outcome = store.save_artifact(&save_request);
    record_add_audit(
        &store,
        &group_id,
        ctx.actor,
        &writer.seat_id,
        now,
        start,
        &outcome,
    );
    let outcome = outcome?;
    let (action, record) = match outcome {
        SaveArtifactOutcome::Created(record) => ("created", record),
        SaveArtifactOutcome::Reconciled(record) => ("reconciled", record),
    };
    let artifact = rule::view(&record)?;
    Ok(ArtifactAdded { action, artifact })
}

fn list(ctx: &Ctx<'_>, request: ListRequest) -> Result<Outcome, Error> {
    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let snapshot = store.read_compat()?;
    let access = resolve_read_access(
        &snapshot,
        &group_id,
        session.as_ref(),
        request.as_seat.as_deref(),
        request.successor,
    )?;
    let visible = snapshot
        .artifacts()
        .list_group(&group_id, access.as_store_access())?;
    let filtered: Vec<_> = visible
        .into_iter()
        .filter(|record| rule::matches_filters(record, request.status, request.visibility))
        .collect();
    let references: Vec<ArtifactCitation> = filtered
        .iter()
        .filter(|record| record.status == ArtifactStatus::Ready)
        .map(rule::citation)
        .collect();

    if request.export_refs {
        return Ok(Outcome::Exported(ArtifactExport {
            group: group_id.as_str().to_owned(),
            successor_scope: request.successor,
            references,
            content_inlined: false,
            grants_authority: false,
            grants_routes: false,
        }));
    }

    let artifacts = filtered
        .iter()
        .map(rule::view)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Outcome::Listed(ArtifactListing {
        group: group_id.as_str().to_owned(),
        status_filter: request.status,
        visibility_filter: request.visibility,
        successor_scope: request.successor,
        artifacts,
        references,
        content_inlined: false,
        grants_authority: false,
        grants_routes: false,
    }))
}

fn show(ctx: &Ctx<'_>, request: ShowRequest) -> Result<ArtifactDetail, Error> {
    let artifact_id = ArtifactId::try_new(request.artifact_id).map_err(|error| {
        Error::from(Failure::Usage("invalid_artifact_input", error.to_string()))
    })?;
    let (store, group_id) = resolve_home_group(ctx.env)?;
    let session = composition::known_session(ctx.env)?;
    let snapshot = store.read_compat()?;
    let access = resolve_read_access(
        &snapshot,
        &group_id,
        session.as_ref(),
        request.as_seat.as_deref(),
        request.successor,
    )?;

    if request.verify {
        drop(snapshot);
        let verification =
            store.verify_artifact(&group_id, &artifact_id, access.as_store_access())?;
        let artifact = rule::view(&verification.record)?;
        let verified =
            verification.verified_byte_size.is_some() && verification.verified_sha256.is_some();
        return Ok(ArtifactDetail {
            verified,
            verified_byte_size: verification.verified_byte_size,
            verified_sha256: verification.verified_sha256,
            successor_scope: request.successor,
            artifact,
        });
    }

    let record = snapshot
        .artifacts()
        .get(&group_id, &artifact_id, access.as_store_access())?
        .ok_or_else(|| Failure::ArtifactNotFound {
            group_id: group_id.to_string(),
            artifact_id: artifact_id.to_string(),
        })?;
    let artifact = rule::view(&record)?;
    Ok(ArtifactDetail {
        verified: false,
        verified_byte_size: None,
        verified_sha256: None,
        successor_scope: request.successor,
        artifact,
    })
}

pub(crate) fn resolve_home_group(env: &Env) -> Result<(HomeStore, GroupId), Error> {
    match composition::resolve_read_target(env)? {
        ReadTarget::Path(_) => Err(Failure::Usage(
            "invalid_group_id",
            "artifact commands require a group ID in formation.sqlite3, not a directory path"
                .to_owned(),
        )
        .into()),
        ReadTarget::Named(name) => {
            let id = GroupId::try_new(name)
                .map_err(|error| Failure::Usage("invalid_group_id", error.to_string()))?;
            if let Some(store) = composition::open_existing_home_store(env)?
                && store.read_compat()?.groups().get(&id)?.is_some()
            {
                return Ok((store, id));
            }
            if composition::legacy_room_exists(env, id.as_str())? {
                return Err(Failure::Refused(
                    "legacy_writer",
                    format!(
                        "`{id}` is a legacy room; durable artifacts require a versioned group \
                         in formation.sqlite3"
                    ),
                )
                .into());
            }
            Err(Failure::GroupNotFound(id.to_string()).into())
        }
        ReadTarget::SoleActive => {
            let Some(store) = composition::open_existing_home_store(env)? else {
                return Err(Failure::Refused(
                    "room_required",
                    "group required: no group is active".to_owned(),
                )
                .into());
            };
            let records = store.read_compat()?.groups().list()?;
            let mut active: Vec<GroupId> = records
                .into_iter()
                .filter(|record| !matches!(record.lifecycle, GroupLifecycle::Closed(_)))
                .map(|record| record.id)
                .collect();
            active.sort_unstable_by(|left, right| left.as_str().cmp(right.as_str()));
            match active.len() {
                0 => Err(Failure::Refused(
                    "room_required",
                    "group required: no group is active".to_owned(),
                )
                .into()),
                1 => Ok((store, active.remove(0))),
                _ => {
                    let names: Vec<&str> = active.iter().map(GroupId::as_str).collect();
                    Err(Failure::Refused(
                        "room_required",
                        format!(
                            "group required: multiple groups are active: {}; pass --group <id>",
                            names.join(", ")
                        ),
                    )
                    .into())
                }
            }
        }
    }
}

/// Resolve and verify the active seat occupant saving an artifact into `target_group`.
///
/// Authority derives strictly from `formation.sqlite3` session routes and seat records (STD-05
/// R1-R3). Self-declared `--as` never widens or overrides a bound session, and cannot impersonate
/// a session-bound seat without its host session.
fn resolve_write_author(
    snapshot: &HomeSnapshot,
    target_group: &GroupId,
    session: Option<&SessionId>,
    as_seat: Option<&str>,
) -> Result<VerifiedWriter, Error> {
    if let Some(session_id) = session {
        let Some(bound) = snapshot.session_route(session_id)? else {
            return Err(Failure::Refused(
                "unauthorized_session",
                "session is not bound to an active seat".to_owned(),
            )
            .into());
        };
        if let Some(explicit) = as_seat {
            reject_invalid_as_in_session(explicit, &bound.name, &bound.group_id)?;
        }
        if bound.group_id != *target_group {
            return Err(Failure::Refused(
                "artifact_unauthorized",
                format!(
                    "caller seat `{}` belongs to group `{}`, not `{target_group}`",
                    bound.name, bound.group_id
                ),
            )
            .into());
        }
        return Ok(VerifiedWriter {
            seat_id: bound.name,
            occupant_generation: bound.generation,
            session_id: Some(session_id.clone()),
        });
    }

    let Some(explicit) = as_seat else {
        return Err(Failure::Refused(
            "seat_required",
            "seat required: run `artifact add` from a joined seat session or pass `--as <seat>` \
             for a sessionless joined seat"
                .to_owned(),
        )
        .into());
    };
    if explicit == "private" {
        return Err(Failure::Refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment"
                .to_owned(),
        )
        .into());
    }
    if matches!(explicit, ADMIRAL | GENERAL) {
        return Err(Failure::Refused(
            "seat_required",
            "saving an artifact requires a verified joined seat; run from a joined session or \
             pass a sessionless joined seat with `--as <seat>`"
                .to_owned(),
        )
        .into());
    }
    if !bounded_identifier(explicit) {
        return Err(Failure::Usage(
            "invalid_identifier",
            "invalid identifier (use 1-96 letters, digits, hyphens or underscores)".to_owned(),
        )
        .into());
    }
    let seat = snapshot
        .group(target_group)?
        .seats()
        .get(explicit)?
        .ok_or_else(|| Failure::SeatNotFound(explicit.to_owned()))?;
    if seat.retired_at.is_some() {
        return Err(Failure::Refused(
            "seat_retired",
            format!("seat `{explicit}` is retired and cannot save artifacts"),
        )
        .into());
    }
    if seat.session_id.is_some() {
        return Err(Failure::Refused(
            "artifact_unauthorized",
            format!("seat `{explicit}` is session-bound; verified session id is required"),
        )
        .into());
    }
    Ok(VerifiedWriter {
        seat_id: seat.name,
        occupant_generation: seat.generation,
        session_id: None,
    })
}

/// Resolve and verify the caller's read scope against `target_group` without touching seat files.
fn resolve_read_access(
    snapshot: &HomeSnapshot,
    target_group: &GroupId,
    session: Option<&SessionId>,
    as_seat: Option<&str>,
    successor: bool,
) -> Result<OwnedReadAccess, Error> {
    if let Some(session_id) = session {
        let Some(bound) = snapshot.session_route(session_id)? else {
            return Err(Failure::Refused(
                "unauthorized_session",
                "session is not bound to an active seat".to_owned(),
            )
            .into());
        };
        if let Some(explicit) = as_seat {
            reject_invalid_as_in_session(explicit, &bound.name, &bound.group_id)?;
        }
        if successor {
            return Ok(OwnedReadAccess::SuccessorGroup {
                successor_group_id: bound.group_id,
                seat_id: bound.name,
                occupant_generation: bound.generation,
                session_id: Some(session_id.clone()),
            });
        }
        return Ok(OwnedReadAccess::VerifiedSeat {
            group_id: bound.group_id,
            seat_id: bound.name,
            occupant_generation: bound.generation,
            session_id: Some(session_id.clone()),
        });
    }

    if let Some(explicit) = as_seat {
        if explicit == "private" {
            return Err(Failure::Refused(
                "private_no_seat",
                "private subagents hold no Formation seat, mailbox, grant or independent \
                 assignment"
                    .to_owned(),
            )
            .into());
        }
        if !matches!(explicit, ADMIRAL | GENERAL) {
            if successor {
                return Err(Failure::Usage(
                    "invalid_artifact_input",
                    "--successor requires an active joined session in the successor group"
                        .to_owned(),
                )
                .into());
            }
            if !bounded_identifier(explicit) {
                return Err(Failure::Usage(
                    "invalid_identifier",
                    "invalid identifier (use 1-96 letters, digits, hyphens or underscores)"
                        .to_owned(),
                )
                .into());
            }
            let seat = snapshot
                .group(target_group)?
                .seats()
                .get(explicit)?
                .ok_or_else(|| Failure::SeatNotFound(explicit.to_owned()))?;
            if seat.retired_at.is_some() {
                return Err(Failure::Refused(
                    "seat_retired",
                    format!("seat `{explicit}` is retired"),
                )
                .into());
            }
            if seat.session_id.is_some() {
                return Err(Failure::Refused(
                    "artifact_unauthorized",
                    format!("seat `{explicit}` is session-bound; verified session id is required"),
                )
                .into());
            }
            return Ok(OwnedReadAccess::VerifiedSeat {
                group_id: target_group.clone(),
                seat_id: seat.name,
                occupant_generation: seat.generation,
                session_id: None,
            });
        }
    }

    if successor {
        return Err(Failure::Usage(
            "invalid_artifact_input",
            "--successor requires an active joined session in a successor group".to_owned(),
        )
        .into());
    }
    Ok(OwnedReadAccess::Operator)
}

fn reject_invalid_as_in_session(
    explicit: &str,
    bound_seat: &str,
    bound_group: &GroupId,
) -> Result<(), Error> {
    if matches!(explicit, ADMIRAL | GENERAL) {
        return Err(Failure::Refused(
            "reserved_seat",
            format!("`{explicit}` is the operator's reserved seat; pass this session's own seat"),
        )
        .into());
    }
    if explicit == "private" {
        return Err(Failure::Refused(
            "private_no_seat",
            "private subagents hold no Formation seat, mailbox, grant or independent assignment"
                .to_owned(),
        )
        .into());
    }
    if !bounded_identifier(explicit) {
        return Err(Failure::Usage(
            "invalid_identifier",
            "invalid identifier (use 1-96 letters, digits, hyphens or underscores)".to_owned(),
        )
        .into());
    }
    if explicit != bound_seat {
        return Err(Failure::Refused(
            "unauthorized_session",
            format!(
                "session is bound to seat `{bound_seat}` in group `{bound_group}`, not `{explicit}`"
            ),
        )
        .into());
    }
    Ok(())
}

/// Fail-open audit trail for `artifact add`, redacting source paths and external references.
fn record_add_audit(
    store: &HomeStore,
    group_id: &GroupId,
    actor: Option<&str>,
    seat_id: &str,
    at: OffsetDateTime,
    start: Instant,
    outcome: &Result<SaveArtifactOutcome, Error>,
) {
    let mut inputs = BTreeMap::new();
    inputs.insert("source".to_owned(), AuditInput::Redacted);
    let (status, target, error_code) = match outcome {
        Ok(saved) => (
            AuditStatus::Success,
            Some(saved.record().artifact_id.as_str().to_owned()),
            None,
        ),
        Err(error) => (AuditStatus::Failure, None, Some(error.code().to_owned())),
    };
    let event = AuditEvent {
        at,
        actor: actor.map(str::to_owned),
        caller: Some(seat_id.to_owned()),
        terminal: false,
        command: "artifact add".to_owned(),
        inputs: Some(inputs),
        status,
        target,
        error_code,
        duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    };
    let written = store.write(|tx| {
        let Ok(group) = tx.group(group_id) else {
            return Ok(());
        };
        let _ = group.audit().append(&event)?;
        Ok(())
    });
    if let Err(error) = written {
        tracing::warn!(error=%error, "could not record Formation artifact audit event");
    }
}
