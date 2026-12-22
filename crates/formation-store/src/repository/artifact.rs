//! Durable verification artifact persistence, private file staging, verification, access checks
//! and consistent manifest-backed home backup and restore.

use cw_base::Error;
use cw_fs::Cap;
use cw_sqlite::rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::contract::{
    ARTIFACT_BACKUP_MANIFEST_VERSION, ArtifactAccess, ArtifactAttribution, ArtifactAuthorRequest,
    ArtifactFileName, ArtifactId, ArtifactOperationId, ArtifactRecord, ArtifactRef, ArtifactSource,
    ArtifactStatus, ArtifactVerification, ArtifactVisibility, BackupArtifactEntry, BackupFileEntry,
    DEFAULT_MAX_ARTIFACT_BYTES, GroupId, GroupLifecycle, HOME_DB_FILENAME, HOME_FORMAT_VERSION,
    HomeBackupManifest, HomeRestoreReport, SaveArtifact, SaveArtifactOutcome, SessionId,
    bounded_identifier, is_valid_sha256_hex,
};
use crate::driver::sqlite;
use crate::error;
use crate::error::Failure;
use crate::repository::{HomeSnapshot, HomeTx, home, scaffold};
use crate::store::HomeStore;

/// Maximum SQLite database file size read during backup hashing or restore (256 MiB).
const MAX_BACKUP_DB_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum serialized backup manifest size read during restore (16 MiB).
const MAX_BACKUP_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

/// Maximum length of an opaque external reference or task reference string.
const MAX_METADATA_TEXT_LEN: usize = 512;

/// Canonical manifest filename inside a backup directory.
const BACKUP_MANIFEST_FILENAME: &str = "manifest.json";

const ARTIFACT_COLUMNS: &str = "group_id, artifact_id, operation_id, status, file_name, \
    original_name, source_kind, author, seat_id, occupant_generation, session_id, \
    import_source_room, import_source_path, import_source_seat, visibility, opaque_ref, \
    byte_size, sha256, task_ref, group_revision, created_at, published_at, last_error";

/// Group-scoped read-only view of persisted artifact metadata inside a [`crate::GroupSnapshot`].
pub struct GroupArtifactRead<'a> {
    pub(crate) conn: &'a Connection,
    pub(crate) group_id: &'a GroupId,
    pub(crate) available: bool,
}

impl GroupArtifactRead<'_> {
    /// Read one artifact metadata record in this group by ID, if present.
    pub fn get(&self, artifact_id: &ArtifactId) -> Result<Option<ArtifactRecord>, Error> {
        if !self.available {
            return Ok(None);
        }
        load_artifact(self.conn, self.group_id, artifact_id)
    }

    /// Read one artifact metadata record in this group by its operation idempotency key.
    pub fn get_by_operation(
        &self,
        operation_id: &ArtifactOperationId,
    ) -> Result<Option<ArtifactRecord>, Error> {
        if !self.available {
            return Ok(None);
        }
        load_artifact_by_operation(self.conn, self.group_id, operation_id)
    }

    /// List all artifact intents in this group (pending, ready and failed) in creation order.
    pub fn list(&self) -> Result<Vec<ArtifactRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        load_group_artifacts(self.conn, self.group_id, false)
    }

    /// List only ready, verified artifact records in this group in creation order.
    pub fn list_ready(&self) -> Result<Vec<ArtifactRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        load_group_artifacts(self.conn, self.group_id, true)
    }

    /// Build portable handoff/export citations for all ready artifacts in this group without
    /// inlining private file bytes.
    pub fn export_refs(&self) -> Result<Vec<ArtifactRef>, Error> {
        let ready = self.list_ready()?;
        Ok(ready.iter().map(ArtifactRecord::to_export_ref).collect())
    }
}

/// Home-wide read-only view of artifact metadata enforcing [`ArtifactAccess`] visibility rules.
pub struct HomeArtifactRead<'a> {
    pub(crate) snapshot: &'a HomeSnapshot,
    pub(crate) available: bool,
}

impl HomeArtifactRead<'_> {
    /// Read one artifact record after verifying that `access` is authorized for `group_id` and the
    /// artifact's visibility policy.
    pub fn get(
        &self,
        group_id: &GroupId,
        artifact_id: &ArtifactId,
        access: ArtifactAccess<'_>,
    ) -> Result<Option<ArtifactRecord>, Error> {
        verify_read_scope(self.snapshot, group_id, access)?;
        if !self.available {
            return Ok(None);
        }
        let Some(record) = load_artifact(&self.snapshot.reader, group_id, artifact_id)? else {
            return Ok(None);
        };
        enforce_visibility_for_access(group_id, record.visibility, access)?;
        Ok(Some(record))
    }

    /// List artifact records in `group_id` visible to `access`.
    pub fn list_group(
        &self,
        group_id: &GroupId,
        access: ArtifactAccess<'_>,
    ) -> Result<Vec<ArtifactRecord>, Error> {
        verify_read_scope(self.snapshot, group_id, access)?;
        if !self.available {
            return Ok(Vec::new());
        }
        let all = load_group_artifacts(&self.snapshot.reader, group_id, false)?;
        let visible = all
            .into_iter()
            .filter(|record| {
                enforce_visibility_for_access(group_id, record.visibility, access).is_ok()
            })
            .collect();
        Ok(visible)
    }

    /// List all ready artifacts across every group in the home, ordered by
    /// `(group_id, artifact_id)`.
    pub fn list_ready(&self) -> Result<Vec<ArtifactRecord>, Error> {
        if !self.available {
            return Ok(Vec::new());
        }
        load_all_ready_artifacts(&self.snapshot.reader)
    }
}

struct PreparedSource {
    file_name: ArtifactFileName,
    original_name: String,
    opaque_ref: Option<String>,
    bytes: Option<Vec<u8>>,
    byte_size: Option<u64>,
    sha256: Option<String>,
    max_bytes: u64,
}

/// Whether verified bytes are made ready at once or left for the caller to publish.
#[derive(Clone, Copy)]
enum Completion {
    Publish,
    Stage,
}

/// Result of publishing and verifying one intent: the ready record and whether this caller's
/// own commit transaction made it ready, rather than a concurrent caller sharing the intent.
struct Published {
    record: ArtifactRecord,
    committed_here: bool,
}

enum IntentPlan {
    AlreadyReady(ArtifactRecord),
    Publish {
        record: ArtifactRecord,
        is_retry: bool,
    },
}

pub(super) type PublishFileFn<'a> = &'a dyn Fn(&Path, &[u8]) -> Result<(), Error>;

pub(super) type ReadBackFn<'a> = &'a dyn Fn(&Path, u64) -> Result<Vec<u8>, Error>;

pub(super) type AfterPublishFn<'a> = &'a dyn Fn(&ArtifactRecord) -> Result<(), Error>;

type VerifiedBackupEntry<'a> = (&'a BackupArtifactEntry, Option<Vec<u8>>);

pub(super) struct PublishHooks<'a> {
    pub(super) publish_file: PublishFileFn<'a>,
    pub(super) read_back: ReadBackFn<'a>,
    pub(super) after_publish_before_commit: AfterPublishFn<'a>,
}

struct RawArtifactRow {
    group_id: String,
    artifact_id: String,
    operation_id: String,
    status: String,
    file_name: String,
    original_name: String,
    source_kind: String,
    author: Option<String>,
    seat_id: Option<String>,
    occupant_generation: Option<i64>,
    session_id: Option<String>,
    import_source_room: Option<String>,
    import_source_path: Option<String>,
    import_source_seat: Option<String>,
    visibility: String,
    opaque_ref: Option<String>,
    byte_size: Option<i64>,
    sha256: Option<String>,
    task_ref: Option<String>,
    group_revision: Option<i64>,
    created_at: i64,
    published_at: Option<i64>,
    last_error: Option<String>,
}

type AttributionColumns<'a> = (
    &'static str,
    Option<&'a str>,
    Option<&'a str>,
    Option<i64>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
);

/// Canonical filesystem path of a file-backed artifact inside `home_root`.
#[must_use]
pub(crate) fn artifact_file_path(
    home_root: &Path,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    file_name: &ArtifactFileName,
) -> PathBuf {
    home_root
        .join("groups")
        .join(group_id.as_str())
        .join("artifacts")
        .join(artifact_id.as_str())
        .join(file_name.as_str())
}

/// Canonical relative path recorded inside a backup manifest for a file-backed artifact.
fn artifact_relative_path(
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    file_name: &ArtifactFileName,
) -> String {
    format!(
        "groups/{}/artifacts/{}/{}",
        group_id.as_str(),
        artifact_id.as_str(),
        file_name.as_str()
    )
}

/// Persist one durable verification artifact or restricted external reference for `home`.
pub(crate) fn save(
    home_store: &HomeStore,
    request: &SaveArtifact<'_>,
) -> Result<SaveArtifactOutcome, Error> {
    save_with_revision(home_store, request, None)
}

pub(crate) fn save_with_revision(
    home_store: &HomeStore,
    request: &SaveArtifact<'_>,
    revision: Option<u64>,
) -> Result<SaveArtifactOutcome, Error> {
    let hooks = PublishHooks {
        publish_file: &default_publish_file,
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    save_checked(home_store, request, revision, Completion::Publish, &hooks)
}

/// Write and verify one artifact's bytes but leave its intent unpublished, so the caller can make
/// it ready in the same transaction as the record that cites it. A repeat of an unpublished
/// intent with the same content and author reuses it, whatever its operation id.
pub(crate) fn stage(
    home_store: &HomeStore,
    request: &SaveArtifact<'_>,
    revision: u64,
) -> Result<ArtifactRecord, Error> {
    let hooks = PublishHooks {
        publish_file: &default_publish_file,
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let outcome = save_checked(
        home_store,
        request,
        Some(revision),
        Completion::Stage,
        &hooks,
    )?;
    Ok(outcome.into_record())
}

/// Make a staged artifact ready inside the caller's transaction.
pub(super) fn publish_staged(
    tx: &HomeTx<'_>,
    record: &ArtifactRecord,
    attribution: ArtifactAuthorRequest<'_>,
    published_at: i64,
) -> Result<(), Error> {
    verify_write_attribution_tx(tx, &record.group_id, attribution)?;
    mark_ready(tx.conn, record, published_at)?;
    Ok(())
}

#[cfg(test)]
pub(super) fn save_with_hooks(
    home_store: &HomeStore,
    request: &SaveArtifact<'_>,
    hooks: &PublishHooks<'_>,
) -> Result<SaveArtifactOutcome, Error> {
    save_checked(home_store, request, None, Completion::Publish, hooks)
}

fn save_checked(
    home_store: &HomeStore,
    request: &SaveArtifact<'_>,
    revision: Option<u64>,
    completion: Completion,
    hooks: &PublishHooks<'_>,
) -> Result<SaveArtifactOutcome, Error> {
    validate_save_request(request)?;
    if revision.is_some() && request.group_revision != revision {
        return Err(Failure::ArtifactInvalidInput("required and recorded revisions differ").into());
    }

    // Check caller authorization before touching any external source file or mutating state.
    let precheck = home_store.read()?;
    verify_write_attribution_snapshot(&precheck, request.group_id, request.attribution)?;
    drop(precheck);

    // Read and hash any regular source file outside SQLite write locks.
    let prepared = prepare_source(request.source, request.visibility)?;

    // Short Tx 1: re-verify authorization under the write lock and record/reconcile pending intent.
    let plan = home_store.write(|tx| {
        require_evidence_revision(tx, request.group_id, revision)?;
        record_or_reconcile_intent(tx, request, &prepared, completion)
    })?;

    match plan {
        IntentPlan::AlreadyReady(record) => {
            verify_record_integrity(home_store.root(), &record, prepared.max_bytes)?;
            Ok(SaveArtifactOutcome::Reconciled(record))
        }
        IntentPlan::Publish { record, is_retry } => {
            let published = publish_and_verify_bytes(
                home_store, &record, &prepared, is_retry, hooks,
            )
            .and_then(|()| match completion {
                Completion::Publish => {
                    (hooks.after_publish_before_commit)(&record)?;
                    commit_ready(home_store, &record, request, revision)
                }
                Completion::Stage => Ok(Published {
                    record: record.clone(),
                    committed_here: true,
                }),
            });
            match published {
                Ok(Published {
                    record: ready_record,
                    committed_here,
                }) => {
                    if is_retry || !committed_here {
                        Ok(SaveArtifactOutcome::Reconciled(ready_record))
                    } else {
                        Ok(SaveArtifactOutcome::Created(ready_record))
                    }
                }
                Err(err) => {
                    let message = err.to_string();
                    let _ = home_store.write(|tx| {
                        mark_intent_failed(tx.conn, &record.group_id, &record.artifact_id, &message)
                    });
                    Err(err)
                }
            }
        }
    }
}

/// Verify one artifact's access scope, readiness, private permissions, byte size and SHA-256.
pub(crate) fn verify(
    home_store: &HomeStore,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    access: ArtifactAccess<'_>,
) -> Result<ArtifactVerification, Error> {
    let snapshot = home_store.read()?;
    verify_read_scope(&snapshot, group_id, access)?;
    let record = snapshot
        .group(group_id)?
        .artifacts()
        .get(artifact_id)?
        .ok_or_else(|| Failure::ArtifactNotFound {
            group_id: group_id.to_string(),
            artifact_id: artifact_id.to_string(),
        })?;
    enforce_visibility_for_access(group_id, record.visibility, access)?;
    drop(snapshot);

    verify_record_integrity(home_store.root(), &record, DEFAULT_MAX_ARTIFACT_BYTES)
}

/// Verify every ready artifact in `group_id` visible to `access`.
pub(crate) fn verify_group(
    home_store: &HomeStore,
    group_id: &GroupId,
    access: ArtifactAccess<'_>,
) -> Result<Vec<ArtifactVerification>, Error> {
    let snapshot = home_store.read()?;
    verify_read_scope(&snapshot, group_id, access)?;
    let records = snapshot.group(group_id)?.artifacts().list_ready()?;
    drop(snapshot);

    let mut verified = Vec::new();
    for record in records {
        if enforce_visibility_for_access(group_id, record.visibility, access).is_err() {
            continue;
        }
        verified.push(verify_record_integrity(
            home_store.root(),
            &record,
            DEFAULT_MAX_ARTIFACT_BYTES,
        )?);
    }
    Ok(verified)
}

/// Read and verify the private bytes of one file-backed artifact after checking `access` and
/// visibility. Refuses restricted external references and tampered or missing bytes.
pub(crate) fn read_bytes(
    home_store: &HomeStore,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    access: ArtifactAccess<'_>,
) -> Result<(ArtifactRecord, Vec<u8>), Error> {
    let snapshot = home_store.read()?;
    verify_read_scope(&snapshot, group_id, access)?;
    let record = snapshot
        .group(group_id)?
        .artifacts()
        .get(artifact_id)?
        .ok_or_else(|| Failure::ArtifactNotFound {
            group_id: group_id.to_string(),
            artifact_id: artifact_id.to_string(),
        })?;
    enforce_visibility_for_access(group_id, record.visibility, access)?;
    drop(snapshot);

    if !record.visibility.stores_local_bytes() {
        return Err(Failure::ArtifactRestrictedContent(record.artifact_id.to_string()).into());
    }
    let bytes =
        verify_and_read_local_bytes(home_store.root(), &record, DEFAULT_MAX_ARTIFACT_BYTES)?;
    Ok((record, bytes))
}

/// Back up `formation.sqlite3` and every ready durable artifact file together against one
/// consistent manifest in `destination`.
pub(crate) fn backup_home(
    home_store: &HomeStore,
    destination: &Path,
    lock_wait: Duration,
    at: i64,
) -> Result<HomeBackupManifest, Error> {
    validate_directory_path(destination, "backup destination")?;
    if !cw_fs::inspect_file(&home_store.db_path()).map_err(Failure::from)? {
        return Err(Failure::HomeNotFound(home_store.root().to_owned()).into());
    }
    prepare_empty_private_dir(destination, "backup destination")?;

    let backup_db_path = destination.join(HOME_DB_FILENAME);
    // VACUUM INTO attaches its destination with this connection's
    // SQLITE_OPEN_NOFOLLOW flag, so SQLite refuses a destination spelled
    // through a symlink component (as `/var` is on macOS) with
    // SQLITE_CANTOPEN_SYMLINK. Hand VACUUM INTO the resolved spelling, as
    // cw_sqlite's own opens resolve the parent directory; the filesystem
    // operations below keep using `backup_db_path` as given.
    let vacuum_db_path = scaffold::canonical(destination)?.join(HOME_DB_FILENAME);
    let backup_db_text = vacuum_db_path
        .to_str()
        .ok_or(Failure::InvalidHomePath("backup path must be valid UTF-8"))?;

    // Take a consistent SQLite snapshot (including committed WAL frames) via VACUUM INTO.
    let writer = sqlite::open_home(home_store.root(), lock_wait)
        .open_writer()
        .map_err(Failure::from)?;
    let _ = home::verify_home_table_format(&writer)?;
    writer
        .execute("VACUUM INTO ?1", [backup_db_text])
        .map_err(error::sql)?;
    drop(writer);

    // Enforce owner-only permissions on the SQLite snapshot inside the private backup directory.
    scaffold::chmod(&backup_db_path, 0o600)?;
    if !cw_fs::inspect_file(&backup_db_path).map_err(Failure::from)? {
        return Err(Failure::BackupCorrupt(
            "SQLite backup snapshot is missing after VACUUM INTO".to_owned(),
        )
        .into());
    }

    // Read the exact ready artifacts committed in the backed-up database snapshot.
    let backup_store = HomeStore::open(destination)?;
    let backup_snap = backup_store.read()?;
    let info = backup_snap.info()?;
    let ready_artifacts = backup_snap.artifacts().list_ready()?;
    let imports = super::import::manifests(&backup_snap)?;
    drop(backup_snap);
    for archive in &imports {
        super::import::copy_recovery(home_store.root(), destination, archive)?;
    }

    // Hash the backed-up SQLite file after closing all connections to it.
    let db_bytes =
        cw_fs::read(&backup_db_path, Cap::bytes(MAX_BACKUP_DB_BYTES)).map_err(|err| {
            Failure::ArtifactFile {
                action: "read",
                path: backup_db_path.clone(),
                source: Box::new(err),
            }
        })?;
    let db_size = u64::try_from(db_bytes.len())
        .map_err(|_| Failure::BackupCorrupt("database size overflow".to_owned()))?;
    let db_sha256 = sha256_hex(&db_bytes);

    let mut manifest_artifacts = Vec::with_capacity(ready_artifacts.len());
    for record in &ready_artifacts {
        if record.visibility.stores_local_bytes() {
            let bytes =
                verify_and_read_local_bytes(home_store.root(), record, DEFAULT_MAX_ARTIFACT_BYTES)?;
            let dest_path = ensure_and_publish_artifact_file(
                destination,
                &record.group_id,
                &record.artifact_id,
                &record.file_name,
                &bytes,
            )?;
            let read_cap = DEFAULT_MAX_ARTIFACT_BYTES.max(record.byte_size.unwrap_or(0));
            let read_back = cw_fs::read(&dest_path, Cap::bytes(read_cap)).map_err(|err| {
                Failure::ArtifactFile {
                    action: "verify backup",
                    path: dest_path.clone(),
                    source: Box::new(err),
                }
            })?;
            let read_size = u64::try_from(read_back.len()).unwrap_or(u64::MAX);
            let read_sha = sha256_hex(&read_back);
            if Some(read_size) != record.byte_size
                || Some(read_sha.as_str()) != record.sha256.as_deref()
            {
                return Err(Failure::BackupCorrupt(format!(
                    "backed-up artifact {}/{} failed read-back digest verification",
                    record.group_id, record.artifact_id
                ))
                .into());
            }
            manifest_artifacts.push(BackupArtifactEntry {
                group_id: record.group_id.clone(),
                artifact_id: record.artifact_id.clone(),
                file_name: record.file_name.clone(),
                visibility: record.visibility,
                opaque_ref: None,
                relative_path: Some(artifact_relative_path(
                    &record.group_id,
                    &record.artifact_id,
                    &record.file_name,
                )),
                byte_size: record.byte_size,
                sha256: record.sha256.clone(),
            });
        } else {
            manifest_artifacts.push(BackupArtifactEntry {
                group_id: record.group_id.clone(),
                artifact_id: record.artifact_id.clone(),
                file_name: record.file_name.clone(),
                visibility: record.visibility,
                opaque_ref: record.opaque_ref.clone(),
                relative_path: None,
                byte_size: record.byte_size,
                sha256: record.sha256.clone(),
            });
        }
    }

    let manifest = HomeBackupManifest {
        manifest_version: ARTIFACT_BACKUP_MANIFEST_VERSION,
        created_at: at,
        home_format_version: info.format_version,
        schema_version: info.schema_version,
        database: BackupFileEntry {
            relative_path: HOME_DB_FILENAME.to_owned(),
            byte_size: db_size,
            sha256: db_sha256,
        },
        artifacts: manifest_artifacts,
        imports,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(Failure::ArtifactEncode)?;
    let manifest_path = destination.join(BACKUP_MANIFEST_FILENAME);
    cw_fs::create_new(&manifest_path, &manifest_bytes).map_err(|err| Failure::ArtifactFile {
        action: "write manifest",
        path: manifest_path.clone(),
        source: Box::new(err),
    })?;
    scaffold::chmod(&manifest_path, 0o400)?;
    Ok(manifest)
}

/// Restore a Formation home database and its durable artifacts from a consistent backup manifest
/// into an empty `destination` directory, verifying every file and database reference before and
/// after restoration.
pub(crate) fn restore_home(
    backup_dir: &Path,
    destination: &Path,
    lock_wait: Duration,
) -> Result<HomeRestoreReport, Error> {
    validate_directory_path(backup_dir, "backup directory")?;
    validate_directory_path(destination, "restore destination")?;

    if !cw_fs::inspect_dir(backup_dir).map_err(Failure::from)? {
        return Err(Failure::BackupCorrupt(format!(
            "backup directory does not exist: {}",
            backup_dir.display()
        ))
        .into());
    }
    if cw_fs::inspect_dir(destination).map_err(Failure::from)?
        && !cw_fs::list(destination).map_err(Failure::from)?.is_empty()
    {
        return Err(
            Failure::BackupConflict("restore destination already exists and is not empty").into(),
        );
    }

    let manifest_path = backup_dir.join(BACKUP_MANIFEST_FILENAME);
    let manifest_bytes = cw_fs::read(&manifest_path, Cap::bytes(MAX_BACKUP_MANIFEST_BYTES))
        .map_err(|err| Failure::BackupCorrupt(format!("cannot read backup manifest: {err}")))?;
    let manifest: HomeBackupManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|err| Failure::BackupCorrupt(format!("invalid backup manifest JSON: {err}")))?;

    validate_manifest_header(&manifest)?;

    // Verify the backed-up SQLite file against the manifest before touching destination.
    let backup_db_path = backup_dir.join(HOME_DB_FILENAME);
    let db_bytes = cw_fs::read(&backup_db_path, Cap::bytes(MAX_BACKUP_DB_BYTES))
        .map_err(|err| Failure::BackupCorrupt(format!("cannot read backed-up database: {err}")))?;
    let actual_db_size = u64::try_from(db_bytes.len())
        .map_err(|_| Failure::BackupCorrupt("database size overflow".to_owned()))?;
    let actual_db_sha = sha256_hex(&db_bytes);
    if actual_db_size != manifest.database.byte_size || actual_db_sha != manifest.database.sha256 {
        return Err(Failure::BackupCorrupt(
            "backed-up formation.sqlite3 digest or size does not match manifest".to_owned(),
        )
        .into());
    }

    // Read the backed-up DB snapshot and cross-check its ready artifacts against the manifest.
    let backup_store = HomeStore::open(backup_dir)?;
    let backup_snap = backup_store.read()?;
    let backup_info = backup_snap.info()?;
    if backup_info.format_version != manifest.home_format_version
        || backup_info.schema_version != manifest.schema_version
    {
        return Err(Failure::BackupCorrupt(
            "backed-up database version does not match manifest metadata".to_owned(),
        )
        .into());
    }
    let db_ready = backup_snap.artifacts().list_ready()?;
    let group_count = backup_snap.groups().list()?.len();
    if super::import::manifests(&backup_snap)? != manifest.imports {
        return Err(Failure::BackupCorrupt(
            "imported histories in the database do not match the backup manifest".to_owned(),
        )
        .into());
    }
    for archive in &manifest.imports {
        super::import::verify_backup(backup_dir, archive)?;
    }
    drop(backup_snap);

    let verified_files = verify_manifest_against_backup_files(backup_dir, &manifest, &db_ready)?;

    // Restore into destination: database first, then lazily create groups/<id>/artifacts/ only for
    // file-backed artifacts present in the manifest.
    prepare_empty_private_dir(destination, "restore destination")?;
    let dest_db_path = destination.join(HOME_DB_FILENAME);
    cw_fs::create_new(&dest_db_path, &db_bytes).map_err(|err| Failure::ArtifactFile {
        action: "restore database",
        path: dest_db_path.clone(),
        source: Box::new(err),
    })?;

    let mut verified_file_artifacts = 0usize;
    let mut verified_restricted_references = 0usize;
    for (entry, bytes_opt) in verified_files {
        if let Some(bytes) = bytes_opt {
            let _ = ensure_and_publish_artifact_file(
                destination,
                &entry.group_id,
                &entry.artifact_id,
                &entry.file_name,
                &bytes,
            )?;
            verified_file_artifacts += 1;
        } else {
            verified_restricted_references += 1;
        }
    }

    for archive in &manifest.imports {
        super::import::copy_recovery(backup_dir, destination, archive)?;
    }

    // Run SQLite integrity check and verify every restored artifact via the public store path.
    let restored = HomeStore::open(destination)?;
    restored.preflight()?;
    sqlite::open_home(destination, lock_wait)
        .check()
        .map_err(Failure::from)?;
    for entry in &manifest.artifacts {
        let verified = verify(
            &restored,
            &entry.group_id,
            &entry.artifact_id,
            ArtifactAccess::Operator,
        )?;
        let (actual_byte_size, actual_sha256) = if entry.visibility.stores_local_bytes() {
            (verified.verified_byte_size, verified.verified_sha256)
        } else {
            (verified.record.byte_size, verified.record.sha256)
        };
        if actual_byte_size != entry.byte_size || actual_sha256 != entry.sha256 {
            return Err(Failure::BackupCorrupt(format!(
                "restored artifact {}/{} did not match manifest verification",
                entry.group_id, entry.artifact_id
            ))
            .into());
        }
    }

    Ok(HomeRestoreReport {
        manifest_version: manifest.manifest_version,
        home_format_version: manifest.home_format_version,
        schema_version: manifest.schema_version,
        database_sha256: manifest.database.sha256,
        group_count,
        verified_file_artifacts,
        verified_restricted_references,
    })
}

fn validate_save_request(request: &SaveArtifact<'_>) -> Result<(), Error> {
    if let Some(task_ref) = request.task_ref
        && (task_ref.is_empty()
            || task_ref.len() > MAX_METADATA_TEXT_LEN
            || task_ref.bytes().any(|byte| byte < 0x20 || byte == 0x7f))
    {
        return Err(Failure::ArtifactInvalidInput(
            "task reference must be non-empty printable text",
        )
        .into());
    }
    if let Some(rev) = request.group_revision
        && rev == 0
    {
        return Err(Failure::ArtifactInvalidInput("group revision must be at least 1").into());
    }
    match request.attribution {
        ArtifactAuthorRequest::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id: _,
        } => {
            if !bounded_identifier(seat_id) {
                return Err(
                    Failure::ArtifactInvalidInput("seat id must be a valid identifier").into(),
                );
            }
            if occupant_generation == 0 {
                return Err(Failure::ArtifactInvalidInput(
                    "occupant generation must be at least 1",
                )
                .into());
            }
        }
        ArtifactAuthorRequest::HistoricalImport {
            source_room,
            source_path,
            source_seat,
        } => {
            if !bounded_identifier(source_room) {
                return Err(Failure::ArtifactInvalidInput(
                    "historical import source room must be a valid identifier",
                )
                .into());
            }
            validate_safe_relative_provenance_path(source_path)?;
            if let Some(seat) = source_seat
                && !bounded_identifier(seat)
            {
                return Err(Failure::ArtifactInvalidInput(
                    "historical import source seat must be a valid identifier",
                )
                .into());
            }
        }
    }
    match (request.source, request.visibility) {
        (
            ArtifactSource::File {
                path, max_bytes, ..
            },
            ArtifactVisibility::GroupPrivate | ArtifactVisibility::Handoff,
        ) => {
            validate_source_file_path(path)?;
            if let Some(cap) = max_bytes
                && cap == 0
            {
                return Err(
                    Failure::ArtifactInvalidInput("max artifact bytes must be positive").into(),
                );
            }
        }
        (
            ArtifactSource::Bytes { bytes, .. },
            ArtifactVisibility::GroupPrivate | ArtifactVisibility::Handoff,
        ) => {
            if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > DEFAULT_MAX_ARTIFACT_BYTES {
                return Err(
                    Failure::ArtifactInvalidInput("artifact bytes exceed the size limit").into(),
                );
            }
        }
        (
            ArtifactSource::File { .. } | ArtifactSource::Bytes { .. },
            ArtifactVisibility::RestrictedReference,
        ) => {
            return Err(Failure::ArtifactInvalidInput(
                "restricted_reference visibility must not copy a local file; supply an opaque \
                 reference instead",
            )
            .into());
        }
        (
            ArtifactSource::RestrictedReference {
                opaque_ref,
                original_name,
                sha256,
                ..
            },
            ArtifactVisibility::RestrictedReference,
        ) => {
            if opaque_ref.is_empty()
                || opaque_ref.len() > MAX_METADATA_TEXT_LEN
                || opaque_ref.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
            {
                return Err(Failure::ArtifactInvalidInput(
                    "opaque reference must be non-empty printable text",
                )
                .into());
            }
            validate_original_name(original_name)?;
            if let Some(digest) = sha256
                && !is_valid_sha256_hex(digest)
            {
                return Err(Failure::ArtifactInvalidInput(
                    "sha256 must be 64 lowercase hexadecimal characters",
                )
                .into());
            }
        }
        (
            ArtifactSource::RestrictedReference { .. },
            ArtifactVisibility::GroupPrivate | ArtifactVisibility::Handoff,
        ) => {
            return Err(Failure::ArtifactInvalidInput(
                "restricted reference source requires restricted_reference visibility",
            )
            .into());
        }
    }
    Ok(())
}

fn validate_source_file_path(path: &Path) -> Result<(), Error> {
    if path.as_os_str().is_empty() {
        return Err(Failure::ArtifactInvalidInput("source path must not be empty").into());
    }
    let Some(text) = path.to_str() else {
        return Err(Failure::ArtifactInvalidInput("source path must be valid UTF-8").into());
    };
    if text.bytes().any(|byte| byte == 0) {
        return Err(Failure::ArtifactInvalidInput("source path must not contain NUL bytes").into());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(Failure::ArtifactInvalidInput(
            "source path must not contain parent directory traversal",
        )
        .into());
    }
    Ok(())
}

fn validate_safe_relative_provenance_path(value: &str) -> Result<(), Error> {
    if value.is_empty()
        || value.len() > MAX_METADATA_TEXT_LEN
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    {
        return Err(Failure::ArtifactInvalidInput(
            "historical import source path must be a non-empty relative path",
        )
        .into());
    }
    for segment in value.split(['/', '\\']) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(Failure::ArtifactInvalidInput(
                "historical import source path must not contain traversal or empty segments",
            )
            .into());
        }
    }
    Ok(())
}

fn validate_original_name(name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > MAX_METADATA_TEXT_LEN
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    {
        return Err(Failure::ArtifactInvalidInput(
            "original name must be a single printable filename without path separators",
        )
        .into());
    }
    Ok(())
}

fn validate_directory_path(path: &Path, label: &'static str) -> Result<(), Error> {
    if path.as_os_str().is_empty() {
        return Err(Failure::InvalidHomePath("path must not be empty").into());
    }
    let Some(text) = path.to_str() else {
        return Err(Failure::InvalidHomePath("path must be valid UTF-8").into());
    };
    if text.bytes().any(|byte| byte == 0) {
        return Err(Failure::InvalidHomePath("path must not contain NUL bytes").into());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(Failure::InvalidHomePath(label).into());
    }
    if !path.is_absolute() {
        return Err(Failure::InvalidHomePath("path must be absolute").into());
    }
    Ok(())
}

fn prepare_source(
    source: ArtifactSource<'_>,
    visibility: ArtifactVisibility,
) -> Result<PreparedSource, Error> {
    match source {
        ArtifactSource::File {
            path,
            file_name,
            max_bytes,
        } => {
            let cap = max_bytes.unwrap_or(DEFAULT_MAX_ARTIFACT_BYTES);
            let raw_name = path.file_name().and_then(|name| name.to_str()).ok_or(
                Failure::ArtifactInvalidInput("source path must end with a valid UTF-8 filename"),
            )?;
            validate_original_name(raw_name)?;
            let safe_name = match file_name {
                Some(explicit) => explicit.clone(),
                None => ArtifactFileName::try_new(raw_name).map_err(|_| {
                    Failure::ArtifactInvalidInput(
                        "source filename is unsafe; pass a validated ArtifactFileName",
                    )
                })?,
            };
            if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                match scaffold::peek(parent)? {
                    scaffold::Entry::Dir => {}
                    scaffold::Entry::Link => {
                        return Err(Failure::ArtifactFile {
                            action: "inspect source parent",
                            path: parent.to_path_buf(),
                            source: Box::new(cw_fs::Error::Symlink {
                                path: parent.to_path_buf(),
                            }),
                        }
                        .into());
                    }
                    scaffold::Entry::Missing => {
                        return Err(Failure::ArtifactFile {
                            action: "inspect source parent",
                            path: parent.to_path_buf(),
                            source: Box::new(cw_fs::Error::Io {
                                action: "inspect",
                                path: parent.to_path_buf(),
                                source: io::Error::from(io::ErrorKind::NotFound),
                            }),
                        }
                        .into());
                    }
                    scaffold::Entry::File { .. } | scaffold::Entry::Other => {
                        return Err(Failure::ArtifactInvalidInput(
                            "source parent is not a directory",
                        )
                        .into());
                    }
                }
            }
            let bytes = scaffold::read(path, cap)?;
            let size = u64::try_from(bytes.len()).map_err(|_| {
                Failure::ArtifactInvalidInput("source file length exceeds supported range")
            })?;
            let digest = sha256_hex(&bytes);
            debug_assert!(visibility.stores_local_bytes());
            Ok(PreparedSource {
                file_name: safe_name,
                original_name: raw_name.to_owned(),
                opaque_ref: None,
                bytes: Some(bytes),
                byte_size: Some(size),
                sha256: Some(digest),
                max_bytes: cap,
            })
        }
        ArtifactSource::Bytes { bytes, file_name } => Ok(PreparedSource {
            file_name: file_name.clone(),
            original_name: file_name.as_str().to_owned(),
            opaque_ref: None,
            bytes: Some(bytes.to_vec()),
            byte_size: Some(u64::try_from(bytes.len()).unwrap_or(u64::MAX)),
            sha256: Some(sha256_hex(bytes)),
            max_bytes: DEFAULT_MAX_ARTIFACT_BYTES,
        }),
        ArtifactSource::RestrictedReference {
            opaque_ref,
            file_name,
            original_name,
            byte_size,
            sha256,
        } => {
            debug_assert!(!visibility.stores_local_bytes());
            Ok(PreparedSource {
                file_name: file_name.clone(),
                original_name: original_name.to_owned(),
                opaque_ref: Some(opaque_ref.to_owned()),
                bytes: None,
                byte_size,
                sha256: sha256.map(str::to_owned),
                max_bytes: DEFAULT_MAX_ARTIFACT_BYTES,
            })
        }
    }
}

fn verify_write_attribution_snapshot(
    snapshot: &HomeSnapshot,
    group_id: &GroupId,
    attribution: ArtifactAuthorRequest<'_>,
) -> Result<(), Error> {
    let group = snapshot.group(group_id)?;
    if matches!(group.record().lifecycle, GroupLifecycle::Closed(_)) {
        return Err(Failure::GroupState("group is closed").into());
    }
    match attribution {
        ArtifactAuthorRequest::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id,
        } => verify_active_seat_snapshot(
            snapshot,
            group_id,
            seat_id,
            occupant_generation,
            session_id,
        ),
        ArtifactAuthorRequest::HistoricalImport { .. } => Ok(()),
    }
}

fn verify_write_attribution_tx(
    tx: &HomeTx<'_>,
    group_id: &GroupId,
    attribution: ArtifactAuthorRequest<'_>,
) -> Result<(), Error> {
    let group = tx.group(group_id)?;
    match attribution {
        ArtifactAuthorRequest::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id,
        } => {
            let seat = group
                .seats()
                .get(seat_id)?
                .ok_or_else(|| Failure::SeatNotFound(seat_id.to_owned()))?;
            if seat.retired_at.is_some() {
                return Err(Failure::SeatRetired(seat_id.to_owned()).into());
            }
            if seat.generation != occupant_generation {
                return Err(Failure::StaleSeatGeneration {
                    seat: seat_id.to_owned(),
                    expected: occupant_generation,
                    actual: seat.generation,
                }
                .into());
            }
            match (seat.session_id.as_ref(), session_id) {
                (Some(bound), Some(supplied)) => {
                    if bound != supplied
                        || !tx.verify_session_route(
                            group_id,
                            seat_id,
                            occupant_generation,
                            supplied,
                        )?
                    {
                        return Err(Failure::ArtifactUnauthorized(
                            "session does not match verified seat and occupant generation",
                        )
                        .into());
                    }
                    Ok(())
                }
                (Some(_), None) => Err(Failure::ArtifactUnauthorized(
                    "seat is session-bound; verified session id is required",
                )
                .into()),
                (None, Some(_)) => {
                    Err(Failure::ArtifactUnauthorized("seat has no bound session").into())
                }
                (None, None) => Ok(()),
            }
        }
        ArtifactAuthorRequest::HistoricalImport { .. } => Ok(()),
    }
}

fn verify_active_seat_snapshot(
    snapshot: &HomeSnapshot,
    group_id: &GroupId,
    seat_id: &str,
    occupant_generation: u64,
    session_id: Option<&SessionId>,
) -> Result<(), Error> {
    if !bounded_identifier(seat_id) || occupant_generation == 0 {
        return Err(Failure::ArtifactUnauthorized(
            "caller seat identity or occupant generation is invalid",
        )
        .into());
    }
    let group = snapshot.group(group_id)?;
    if matches!(group.record().lifecycle, GroupLifecycle::Closed(_)) {
        return Err(Failure::ArtifactUnauthorized(
            "active seat authorization requires a non-closed group",
        )
        .into());
    }
    let seat = group
        .seats()
        .get(seat_id)?
        .ok_or_else(|| Failure::SeatNotFound(seat_id.to_owned()))?;
    if seat.retired_at.is_some() {
        return Err(Failure::SeatRetired(seat_id.to_owned()).into());
    }
    if seat.generation != occupant_generation {
        return Err(Failure::StaleSeatGeneration {
            seat: seat_id.to_owned(),
            expected: occupant_generation,
            actual: seat.generation,
        }
        .into());
    }
    match (seat.session_id.as_ref(), session_id) {
        (Some(bound), Some(supplied)) => {
            if bound != supplied
                || !snapshot.verify_session_route(
                    group_id,
                    seat_id,
                    occupant_generation,
                    supplied,
                )?
            {
                return Err(Failure::ArtifactUnauthorized(
                    "session does not match verified seat and occupant generation",
                )
                .into());
            }
            Ok(())
        }
        (Some(_), None) => Err(Failure::ArtifactUnauthorized(
            "seat is session-bound; verified session id is required",
        )
        .into()),
        (None, Some(_)) => Err(Failure::ArtifactUnauthorized("seat has no bound session").into()),
        (None, None) => Ok(()),
    }
}

fn verify_read_scope(
    snapshot: &HomeSnapshot,
    target_group: &GroupId,
    access: ArtifactAccess<'_>,
) -> Result<(), Error> {
    // Ensure target group exists first (so missing group returns GroupNotFound).
    let _ = snapshot.group(target_group)?;
    match access {
        ArtifactAccess::Operator => Ok(()),
        ArtifactAccess::VerifiedSeat {
            group_id,
            seat_id,
            occupant_generation,
            session_id,
        } => {
            if group_id != target_group {
                return Err(Failure::ArtifactUnauthorized(
                    "caller seat belongs to a different group; use successor citation for \
                     cross-group handoff artifacts",
                )
                .into());
            }
            verify_active_seat_snapshot(
                snapshot,
                group_id,
                seat_id,
                occupant_generation,
                session_id,
            )
        }
        ArtifactAccess::SuccessorGroup {
            successor_group_id,
            seat_id,
            occupant_generation,
            session_id,
        } => {
            if successor_group_id == target_group {
                return Err(Failure::ArtifactUnauthorized(
                    "successor group citation must reference a distinct prior group",
                )
                .into());
            }
            verify_active_seat_snapshot(
                snapshot,
                successor_group_id,
                seat_id,
                occupant_generation,
                session_id,
            )
        }
    }
}

fn enforce_visibility_for_access(
    target_group: &GroupId,
    visibility: ArtifactVisibility,
    access: ArtifactAccess<'_>,
) -> Result<(), Error> {
    match (visibility, access) {
        (
            ArtifactVisibility::GroupPrivate
            | ArtifactVisibility::Handoff
            | ArtifactVisibility::RestrictedReference,
            ArtifactAccess::Operator,
        ) => Ok(()),
        (
            ArtifactVisibility::GroupPrivate
            | ArtifactVisibility::Handoff
            | ArtifactVisibility::RestrictedReference,
            ArtifactAccess::VerifiedSeat { group_id, .. },
        ) if group_id == target_group => Ok(()),
        (ArtifactVisibility::Handoff, ArtifactAccess::SuccessorGroup { .. }) => Ok(()),
        (
            ArtifactVisibility::GroupPrivate | ArtifactVisibility::RestrictedReference,
            ArtifactAccess::SuccessorGroup { .. },
        ) => Err(Failure::ArtifactUnauthorized(
            "artifact visibility does not permit successor group access",
        )
        .into()),
        (
            ArtifactVisibility::GroupPrivate
            | ArtifactVisibility::Handoff
            | ArtifactVisibility::RestrictedReference,
            ArtifactAccess::VerifiedSeat { .. },
        ) => Err(Failure::ArtifactUnauthorized("caller seat belongs to a different group").into()),
    }
}

fn require_evidence_revision(
    tx: &HomeTx<'_>,
    group_id: &GroupId,
    revision: Option<u64>,
) -> Result<(), Error> {
    if let Some(revision) = revision {
        let group = tx.group(group_id)?;
        if group.record().revision != revision
            || matches!(group.record().lifecycle, GroupLifecycle::Closed(_))
        {
            return Err(Failure::GroupState("evidence requires the current group revision").into());
        }
    }
    Ok(())
}

fn record_or_reconcile_intent(
    tx: &HomeTx<'_>,
    request: &SaveArtifact<'_>,
    prepared: &PreparedSource,
    completion: Completion,
) -> Result<IntentPlan, Error> {
    verify_write_attribution_tx(tx, request.group_id, request.attribution)?;
    let expected_attribution = to_owned_attribution(request.attribution);
    let matches = |existing: &ArtifactRecord| {
        intent_matches(existing, request, prepared, &expected_attribution)
    };

    let existing =
        match load_artifact_by_operation(tx.conn, request.group_id, request.operation_id)? {
            Some(existing) if !matches(&existing) => {
                return Err(Failure::ArtifactConflict(
                    "operation id is already bound to a different artifact intent",
                )
                .into());
            }
            None if matches!(completion, Completion::Stage) => {
                load_group_artifacts(tx.conn, request.group_id, false)?
                    .into_iter()
                    .find(|row| row.status != ArtifactStatus::Ready && matches(row))
            }
            existing => existing,
        };
    if let Some(existing) = existing {
        return match existing.status {
            ArtifactStatus::Ready => Ok(IntentPlan::AlreadyReady(existing)),
            ArtifactStatus::Pending | ArtifactStatus::Failed => {
                tx.conn
                    .execute(
                        "UPDATE group_artifact
                            SET status = 'pending', last_error = NULL
                          WHERE group_id = ?1
                            AND artifact_id = ?2
                            AND status IN ('pending', 'failed')",
                        params![existing.group_id.as_str(), existing.artifact_id.as_str()],
                    )
                    .map_err(error::sql)?;
                let record = ArtifactRecord {
                    status: ArtifactStatus::Pending,
                    last_error: None,
                    ..existing
                };
                Ok(IntentPlan::Publish {
                    record,
                    is_retry: true,
                })
            }
        };
    }

    let artifact_id = allocate_unique_artifact_id(tx.conn, request.group_id)?;
    let (
        source_kind,
        author,
        seat_id,
        occupant_generation,
        session_id,
        import_source_room,
        import_source_path,
        import_source_seat,
    ) = attribution_to_columns(&expected_attribution)?;

    let byte_size_sql = prepared
        .byte_size
        .map(u64_to_sql_non_negative)
        .transpose()?;
    let group_revision_sql = request
        .group_revision
        .map(u64_to_sql_positive)
        .transpose()?;

    tx.conn
        .execute(
            "INSERT INTO group_artifact(
                group_id, artifact_id, operation_id, status, file_name, original_name,
                source_kind, author, seat_id, occupant_generation, session_id,
                import_source_room, import_source_path, import_source_seat,
                visibility, opaque_ref, byte_size, sha256, task_ref, group_revision,
                created_at, published_at, last_error
             ) VALUES (
                ?1, ?2, ?3, 'pending', ?4, ?5,
                ?6, ?7, ?8, ?9, ?10,
                ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18, ?19,
                ?20, NULL, NULL
             )",
            params![
                request.group_id.as_str(),
                artifact_id.as_str(),
                request.operation_id.as_str(),
                prepared.file_name.as_str(),
                prepared.original_name.as_str(),
                source_kind,
                author,
                seat_id,
                occupant_generation,
                session_id,
                import_source_room,
                import_source_path,
                import_source_seat,
                request.visibility.as_str(),
                prepared.opaque_ref.as_deref(),
                byte_size_sql,
                prepared.sha256.as_deref(),
                request.task_ref,
                group_revision_sql,
                request.at,
            ],
        )
        .map_err(error::sql)?;

    let record = ArtifactRecord {
        group_id: request.group_id.clone(),
        artifact_id,
        operation_id: request.operation_id.clone(),
        status: ArtifactStatus::Pending,
        file_name: prepared.file_name.clone(),
        original_name: prepared.original_name.clone(),
        attribution: expected_attribution,
        visibility: request.visibility,
        opaque_ref: prepared.opaque_ref.clone(),
        byte_size: prepared.byte_size,
        sha256: prepared.sha256.clone(),
        task_ref: request.task_ref.map(str::to_owned),
        group_revision: request.group_revision,
        created_at: request.at,
        published_at: None,
        last_error: None,
    };
    Ok(IntentPlan::Publish {
        record,
        is_retry: false,
    })
}

fn publish_and_verify_bytes(
    home_store: &HomeStore,
    record: &ArtifactRecord,
    prepared: &PreparedSource,
    is_retry: bool,
    hooks: &PublishHooks<'_>,
) -> Result<(), Error> {
    if record.visibility.stores_local_bytes() {
        let bytes = prepared.bytes.as_deref().ok_or_else(|| {
            Failure::HomeCorrupt("file-backed artifact missing staged bytes".to_owned())
        })?;
        let expected_size = prepared.byte_size.ok_or_else(|| {
            Failure::HomeCorrupt("file-backed artifact missing expected byte size".to_owned())
        })?;
        let expected_sha = prepared.sha256.as_deref().ok_or_else(|| {
            Failure::HomeCorrupt("file-backed artifact missing expected sha256".to_owned())
        })?;

        let artifact_dir =
            ensure_private_artifact_dir(home_store.root(), &record.group_id, &record.artifact_id)?;
        let dest_path = artifact_dir.join(record.file_name.as_str());

        let exists = cw_fs::inspect_file(&dest_path).map_err(|err| Failure::ArtifactFile {
            action: "inspect destination",
            path: dest_path.clone(),
            source: Box::new(err),
        })?;
        // A pending intent is shared by every concurrent caller with the same operation id, so
        // the destination may already hold bytes a peer published. Never overwrite it: adopt it
        // below only when the read-back verification proves it matches this intent.
        let mut adopted_existing = exists;
        if !exists && let Err(err) = (hooks.publish_file)(&dest_path, bytes) {
            // Losing the exclusive create to a peer leaves the peer's file in place.
            // Only that conflict may adopt the existing file; any other publish
            // failure (for example a directory-sync error after the bytes landed)
            // propagates unchanged instead of being swallowed or masked.
            if err.code() != "artifact_conflict"
                || !cw_fs::inspect_file(&dest_path).unwrap_or(false)
            {
                return Err(err);
            }
            adopted_existing = true;
        }

        // Mandatory read-back verification before marking ready.
        let read_back = (hooks.read_back)(&dest_path, prepared.max_bytes)?;
        let actual_size = u64::try_from(read_back.len()).unwrap_or(u64::MAX);
        let actual_sha = sha256_hex(&read_back);
        if actual_size != expected_size || actual_sha != expected_sha {
            if adopted_existing && !is_retry {
                return Err(Failure::ArtifactConflict(
                    "artifact destination already exists; overwrite refused",
                )
                .into());
            }
            return Err(Failure::ArtifactVerificationFailed(format!(
                "published artifact {}/{} failed read-back verification (expected {expected_size} \
                 bytes {expected_sha}, got {actual_size} bytes {actual_sha})",
                record.group_id, record.artifact_id
            ))
            .into());
        }

        // Only a verified adopted file becomes read-only: a rejected foreign
        // file keeps the permissions its owner chose.
        if adopted_existing {
            scaffold::chmod(&dest_path, 0o400)?;
        }
    }
    Ok(())
}

/// Short Tx 2: mark the intent ready only after its bytes are published and verified.
fn commit_ready(
    home_store: &HomeStore,
    record: &ArtifactRecord,
    request: &SaveArtifact<'_>,
    revision: Option<u64>,
) -> Result<Published, Error> {
    home_store.write(|tx| {
        require_evidence_revision(tx, &record.group_id, revision)?;
        if revision.is_some() {
            verify_write_attribution_tx(tx, &record.group_id, request.attribution)?;
        }
        mark_ready(tx.conn, record, request.at)
    })
}

/// A peer that shares this intent may have failed it meanwhile; the verified bytes make it ready
/// again, as a retry would. A peer that already made it ready is reconciled, not an error.
fn mark_ready(
    conn: &Connection,
    record: &ArtifactRecord,
    published_at: i64,
) -> Result<Published, Error> {
    let updated = conn
        .execute(
            "UPDATE group_artifact
                SET status = 'ready', published_at = ?3, last_error = NULL
              WHERE group_id = ?1 AND artifact_id = ?2 AND status IN ('pending', 'failed')",
            params![
                record.group_id.as_str(),
                record.artifact_id.as_str(),
                published_at,
            ],
        )
        .map_err(error::sql)?;
    if updated == 1 {
        return Ok(Published {
            record: ArtifactRecord {
                status: ArtifactStatus::Ready,
                published_at: Some(published_at),
                last_error: None,
                ..record.clone()
            },
            committed_here: true,
        });
    }
    match load_artifact(conn, &record.group_id, &record.artifact_id)? {
        Some(current)
            if current.status == ArtifactStatus::Ready
                && current.operation_id == record.operation_id
                && current.byte_size == record.byte_size
                && current.sha256 == record.sha256 =>
        {
            Ok(Published {
                record: current,
                committed_here: false,
            })
        }
        _ => Err(
            Failure::ArtifactConflict("artifact intent was no longer pending during commit").into(),
        ),
    }
}

pub(super) fn default_publish_file(dest_path: &Path, bytes: &[u8]) -> Result<(), Error> {
    match cw_fs::create_new(dest_path, bytes) {
        Ok(()) => {}
        Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
            return Err(Failure::ArtifactConflict(
                "artifact destination already exists; overwrite refused",
            )
            .into());
        }
        Err(err) => {
            return Err(Failure::ArtifactFile {
                action: "publish",
                path: dest_path.to_path_buf(),
                source: Box::new(err),
            }
            .into());
        }
    }
    scaffold::chmod(dest_path, 0o400)?;
    Ok(())
}

pub(super) fn default_read_back(dest_path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    cw_fs::read(dest_path, Cap::bytes(cap)).map_err(|err| {
        Failure::ArtifactFile {
            action: "verify",
            path: dest_path.to_path_buf(),
            source: Box::new(err),
        }
        .into()
    })
}

fn mark_intent_failed(
    conn: &Connection,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    reason: &str,
) -> Result<(), Error> {
    conn.execute(
        "UPDATE group_artifact
            SET status = 'failed', last_error = ?3
          WHERE group_id = ?1 AND artifact_id = ?2 AND status = 'pending'",
        params![group_id.as_str(), artifact_id.as_str(), reason],
    )
    .map_err(error::sql)?;
    Ok(())
}

fn verify_record_integrity(
    home_root: &Path,
    record: &ArtifactRecord,
    max_bytes: u64,
) -> Result<ArtifactVerification, Error> {
    if record.status != ArtifactStatus::Ready {
        return Err(Failure::ArtifactNotReady {
            artifact_id: record.artifact_id.to_string(),
            status: record.status.as_str().to_owned(),
        }
        .into());
    }
    if !record.visibility.stores_local_bytes() {
        return Ok(ArtifactVerification {
            record: record.clone(),
            verified_byte_size: None,
            verified_sha256: None,
        });
    }
    let bytes = verify_and_read_local_bytes(home_root, record, max_bytes)?;
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let sha = sha256_hex(&bytes);
    Ok(ArtifactVerification {
        record: record.clone(),
        verified_byte_size: Some(size),
        verified_sha256: Some(sha),
    })
}

fn verify_and_read_local_bytes(
    home_root: &Path,
    record: &ArtifactRecord,
    max_bytes: u64,
) -> Result<Vec<u8>, Error> {
    if record.status != ArtifactStatus::Ready {
        return Err(Failure::ArtifactNotReady {
            artifact_id: record.artifact_id.to_string(),
            status: record.status.as_str().to_owned(),
        }
        .into());
    }
    let expected_size = record.byte_size.ok_or_else(|| {
        Failure::HomeCorrupt(format!(
            "ready artifact {}/{} is missing byte_size",
            record.group_id, record.artifact_id
        ))
    })?;
    let expected_sha = record.sha256.as_deref().ok_or_else(|| {
        Failure::HomeCorrupt(format!(
            "ready artifact {}/{} is missing sha256",
            record.group_id, record.artifact_id
        ))
    })?;
    let path = inspect_private_artifact_tree(
        home_root,
        &record.group_id,
        &record.artifact_id,
        &record.file_name,
    )?;
    let read_cap = max_bytes.max(expected_size);
    let bytes = cw_fs::read(&path, Cap::bytes(read_cap)).map_err(|err| {
        Failure::ArtifactVerificationFailed(format!(
            "cannot read artifact {}/{}: {err}",
            record.group_id, record.artifact_id
        ))
    })?;
    let actual_size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let actual_sha = sha256_hex(&bytes);
    if actual_size != expected_size || actual_sha != expected_sha {
        return Err(Failure::ArtifactVerificationFailed(format!(
            "artifact {}/{} bytes do not match recorded digest (expected {expected_size} bytes \
             {expected_sha}, got {actual_size} bytes {actual_sha})",
            record.group_id, record.artifact_id
        ))
        .into());
    }
    Ok(bytes)
}

fn ensure_private_artifact_dir(
    home_root: &Path,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
) -> Result<PathBuf, Error> {
    if !cw_fs::inspect_dir(home_root).map_err(Failure::from)? {
        return Err(Failure::HomeNotFound(home_root.to_owned()).into());
    }
    let groups_dir = home_root.join("groups");
    ensure_private_dir(&groups_dir)?;
    let group_dir = groups_dir.join(group_id.as_str());
    ensure_private_dir(&group_dir)?;
    let artifacts_dir = group_dir.join("artifacts");
    ensure_private_dir(&artifacts_dir)?;
    let artifact_dir = artifacts_dir.join(artifact_id.as_str());
    ensure_private_dir(&artifact_dir)?;
    Ok(artifact_dir)
}

fn ensure_private_dir(dir: &Path) -> Result<(), Error> {
    if !cw_fs::inspect_dir(dir).map_err(|err| Failure::ArtifactFile {
        action: "inspect",
        path: dir.to_path_buf(),
        source: Box::new(err),
    })? {
        cw_fs::create_private_dir(dir).map_err(|err| Failure::ArtifactFile {
            action: "create",
            path: dir.to_path_buf(),
            source: Box::new(err),
        })?;
        let _ = cw_fs::inspect_dir(dir).map_err(|err| Failure::ArtifactFile {
            action: "inspect",
            path: dir.to_path_buf(),
            source: Box::new(err),
        })?;
    }
    Ok(())
}

fn inspect_private_artifact_tree(
    home_root: &Path,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    file_name: &ArtifactFileName,
) -> Result<PathBuf, Error> {
    let groups_dir = home_root.join("groups");
    let group_dir = groups_dir.join(group_id.as_str());
    let artifacts_dir = group_dir.join("artifacts");
    let artifact_dir = artifacts_dir.join(artifact_id.as_str());
    for dir in [
        home_root,
        &groups_dir,
        &group_dir,
        &artifacts_dir,
        &artifact_dir,
    ] {
        let present = cw_fs::inspect_dir(dir).map_err(|err| {
            Failure::ArtifactVerificationFailed(format!(
                "artifact directory {} failed privacy check: {err}",
                dir.display()
            ))
        })?;
        if !present {
            return Err(Failure::ArtifactVerificationFailed(format!(
                "artifact directory is missing: {}",
                dir.display()
            ))
            .into());
        }
    }
    let file_path = artifact_dir.join(file_name.as_str());
    let present = cw_fs::inspect_file(&file_path).map_err(|err| {
        Failure::ArtifactVerificationFailed(format!(
            "artifact file {} failed privacy/regular-file check: {err}",
            file_path.display()
        ))
    })?;
    if !present {
        return Err(Failure::ArtifactVerificationFailed(format!(
            "artifact file is missing: {}",
            file_path.display()
        ))
        .into());
    }
    Ok(file_path)
}

fn ensure_and_publish_artifact_file(
    root: &Path,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
    file_name: &ArtifactFileName,
    bytes: &[u8],
) -> Result<PathBuf, Error> {
    let dir = ensure_private_artifact_dir(root, group_id, artifact_id)?;
    let path = dir.join(file_name.as_str());
    default_publish_file(&path, bytes)?;
    Ok(path)
}

fn prepare_empty_private_dir(dir: &Path, label: &'static str) -> Result<(), Error> {
    if cw_fs::inspect_dir(dir).map_err(Failure::from)? {
        if !cw_fs::list(dir).map_err(Failure::from)?.is_empty() {
            return Err(Failure::BackupConflict(label).into());
        }
    } else {
        cw_fs::create_private_dir(dir).map_err(Failure::from)?;
        let _ = cw_fs::inspect_dir(dir).map_err(Failure::from)?;
    }
    Ok(())
}

fn validate_manifest_header(manifest: &HomeBackupManifest) -> Result<(), Error> {
    if manifest.manifest_version != ARTIFACT_BACKUP_MANIFEST_VERSION {
        return Err(Failure::BackupCorrupt(format!(
            "unsupported backup manifest version {} (expected {ARTIFACT_BACKUP_MANIFEST_VERSION})",
            manifest.manifest_version
        ))
        .into());
    }
    if manifest.home_format_version != HOME_FORMAT_VERSION {
        return Err(Failure::UnsupportedHomeFormat {
            found: manifest.home_format_version,
            supported: HOME_FORMAT_VERSION,
        }
        .into());
    }
    if manifest.database.relative_path != HOME_DB_FILENAME {
        return Err(Failure::BackupCorrupt(format!(
            "unexpected backup database path: {}",
            manifest.database.relative_path
        ))
        .into());
    }
    if !is_valid_sha256_hex(&manifest.database.sha256) {
        return Err(Failure::BackupCorrupt(
            "invalid database sha256 in backup manifest".to_owned(),
        )
        .into());
    }
    Ok(())
}

fn verify_manifest_against_backup_files<'a>(
    backup_dir: &Path,
    manifest: &'a HomeBackupManifest,
    db_ready: &[ArtifactRecord],
) -> Result<Vec<VerifiedBackupEntry<'a>>, Error> {
    if manifest.artifacts.len() != db_ready.len() {
        return Err(Failure::BackupCorrupt(format!(
            "backup manifest lists {} artifacts but backed-up database records {} ready artifacts",
            manifest.artifacts.len(),
            db_ready.len()
        ))
        .into());
    }
    let mut seen = BTreeSet::new();
    let mut verified = Vec::with_capacity(manifest.artifacts.len());
    for (entry, record) in manifest.artifacts.iter().zip(db_ready.iter()) {
        if !seen.insert((entry.group_id.clone(), entry.artifact_id.clone())) {
            return Err(Failure::BackupCorrupt(format!(
                "duplicate artifact entry {}/{} in backup manifest",
                entry.group_id, entry.artifact_id
            ))
            .into());
        }
        if entry.group_id != record.group_id
            || entry.artifact_id != record.artifact_id
            || entry.file_name != record.file_name
            || entry.visibility != record.visibility
            || entry.opaque_ref != record.opaque_ref
            || entry.byte_size != record.byte_size
            || entry.sha256 != record.sha256
        {
            return Err(Failure::BackupCorrupt(format!(
                "backup manifest entry {}/{} does not match backed-up database metadata",
                entry.group_id, entry.artifact_id
            ))
            .into());
        }
        if entry.visibility.stores_local_bytes() {
            let expected_rel =
                artifact_relative_path(&entry.group_id, &entry.artifact_id, &entry.file_name);
            if entry.relative_path.as_deref() != Some(expected_rel.as_str()) {
                return Err(Failure::BackupCorrupt(format!(
                    "unsafe or mismatched relative path for {}/{} in backup manifest",
                    entry.group_id, entry.artifact_id
                ))
                .into());
            }
            let expected_size = entry.byte_size.ok_or_else(|| {
                Failure::BackupCorrupt(format!(
                    "manifest file artifact {}/{} missing byte_size",
                    entry.group_id, entry.artifact_id
                ))
            })?;
            let expected_sha = entry.sha256.as_deref().ok_or_else(|| {
                Failure::BackupCorrupt(format!(
                    "manifest file artifact {}/{} missing sha256",
                    entry.group_id, entry.artifact_id
                ))
            })?;
            if !is_valid_sha256_hex(expected_sha) {
                return Err(Failure::BackupCorrupt(format!(
                    "invalid sha256 for {}/{} in backup manifest",
                    entry.group_id, entry.artifact_id
                ))
                .into());
            }
            let file_path = inspect_private_artifact_tree(
                backup_dir,
                &entry.group_id,
                &entry.artifact_id,
                &entry.file_name,
            )
            .map_err(|err| {
                Failure::BackupCorrupt(format!(
                    "backed-up artifact {}/{} failed inspection: {err}",
                    entry.group_id, entry.artifact_id
                ))
            })?;
            let read_cap = DEFAULT_MAX_ARTIFACT_BYTES.max(expected_size);
            let bytes = cw_fs::read(&file_path, Cap::bytes(read_cap)).map_err(|err| {
                Failure::BackupCorrupt(format!(
                    "cannot read backed-up artifact {}/{}: {err}",
                    entry.group_id, entry.artifact_id
                ))
            })?;
            let actual_size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            let actual_sha = sha256_hex(&bytes);
            if actual_size != expected_size || actual_sha != expected_sha {
                return Err(Failure::BackupCorrupt(format!(
                    "backed-up artifact {}/{} failed digest verification",
                    entry.group_id, entry.artifact_id
                ))
                .into());
            }
            verified.push((entry, Some(bytes)));
        } else {
            if entry.relative_path.is_some() {
                return Err(Failure::BackupCorrupt(format!(
                    "restricted reference {}/{} must not name a local file in backup manifest",
                    entry.group_id, entry.artifact_id
                ))
                .into());
            }
            verified.push((entry, None));
        }
    }
    Ok(verified)
}

fn intent_matches(
    existing: &ArtifactRecord,
    request: &SaveArtifact<'_>,
    prepared: &PreparedSource,
    expected_attribution: &ArtifactAttribution,
) -> bool {
    existing.file_name == prepared.file_name
        && existing.original_name == prepared.original_name
        && existing.attribution == *expected_attribution
        && existing.visibility == request.visibility
        && existing.opaque_ref == prepared.opaque_ref
        && existing.byte_size == prepared.byte_size
        && existing.sha256 == prepared.sha256
        && existing.task_ref.as_deref() == request.task_ref
        && existing.group_revision == request.group_revision
}

fn to_owned_attribution(request: ArtifactAuthorRequest<'_>) -> ArtifactAttribution {
    match request {
        ArtifactAuthorRequest::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id,
        } => ArtifactAttribution::VerifiedSeat {
            seat_id: seat_id.to_owned(),
            occupant_generation,
            session_id: session_id.cloned(),
        },
        ArtifactAuthorRequest::HistoricalImport {
            source_room,
            source_path,
            source_seat,
        } => ArtifactAttribution::HistoricalImport {
            source_room: source_room.to_owned(),
            source_path: source_path.to_owned(),
            source_seat: source_seat.map(str::to_owned),
        },
    }
}

fn attribution_to_columns(
    attribution: &ArtifactAttribution,
) -> Result<AttributionColumns<'_>, Error> {
    match attribution {
        ArtifactAttribution::VerifiedSeat {
            seat_id,
            occupant_generation,
            session_id,
        } => Ok((
            "live_seat",
            Some(seat_id.as_str()),
            Some(seat_id.as_str()),
            Some(u64_to_sql_positive(*occupant_generation)?),
            session_id.as_ref().map(SessionId::as_str),
            None,
            None,
            None,
        )),
        ArtifactAttribution::HistoricalImport {
            source_room,
            source_path,
            source_seat,
        } => Ok((
            "historical_import",
            None,
            None,
            None,
            None,
            Some(source_room.as_str()),
            Some(source_path.as_str()),
            source_seat.as_deref(),
        )),
    }
}

fn allocate_unique_artifact_id(conn: &Connection, group_id: &GroupId) -> Result<ArtifactId, Error> {
    loop {
        let suffix: String = conn
            .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
            .map_err(error::sql)?;
        let candidate = ArtifactId::try_new(format!("art-{suffix}")).map_err(|_| {
            Failure::HomeCorrupt(format!("generated invalid artifact id: art-{suffix}"))
        })?;
        let exists: bool = conn
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM group_artifact WHERE group_id = ?1 AND artifact_id = ?2
                 )",
                params![group_id.as_str(), candidate.as_str()],
                |row| row.get(0),
            )
            .map_err(error::sql)?;
        if !exists {
            return Ok(candidate);
        }
    }
}

pub(super) fn load_artifact(
    conn: &Connection,
    group_id: &GroupId,
    artifact_id: &ArtifactId,
) -> Result<Option<ArtifactRecord>, Error> {
    let query = format!(
        "SELECT {ARTIFACT_COLUMNS} FROM group_artifact
          WHERE group_id = ?1 AND artifact_id = ?2"
    );
    let raw = conn
        .query_row(
            &query,
            params![group_id.as_str(), artifact_id.as_str()],
            decode_raw_artifact,
        )
        .optional()
        .map_err(error::sql)?;
    raw.map(validate_raw_artifact).transpose()
}

fn load_artifact_by_operation(
    conn: &Connection,
    group_id: &GroupId,
    operation_id: &ArtifactOperationId,
) -> Result<Option<ArtifactRecord>, Error> {
    let query = format!(
        "SELECT {ARTIFACT_COLUMNS} FROM group_artifact
          WHERE group_id = ?1 AND operation_id = ?2"
    );
    let raw = conn
        .query_row(
            &query,
            params![group_id.as_str(), operation_id.as_str()],
            decode_raw_artifact,
        )
        .optional()
        .map_err(error::sql)?;
    raw.map(validate_raw_artifact).transpose()
}

fn load_group_artifacts(
    conn: &Connection,
    group_id: &GroupId,
    ready_only: bool,
) -> Result<Vec<ArtifactRecord>, Error> {
    let query = if ready_only {
        format!(
            "SELECT {ARTIFACT_COLUMNS} FROM group_artifact
              WHERE group_id = ?1 AND status = 'ready'
              ORDER BY created_at ASC, artifact_id ASC"
        )
    } else {
        format!(
            "SELECT {ARTIFACT_COLUMNS} FROM group_artifact
              WHERE group_id = ?1
              ORDER BY created_at ASC, artifact_id ASC"
        )
    };
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([group_id.as_str()], decode_raw_artifact)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter().map(validate_raw_artifact).collect()
}

fn load_all_ready_artifacts(conn: &Connection) -> Result<Vec<ArtifactRecord>, Error> {
    let query = format!(
        "SELECT {ARTIFACT_COLUMNS} FROM group_artifact
          WHERE status = 'ready'
          ORDER BY group_id ASC, artifact_id ASC"
    );
    let mut stmt = conn.prepare(&query).map_err(error::sql)?;
    let rows = stmt
        .query_map([], decode_raw_artifact)
        .map_err(error::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error::sql)?;
    rows.into_iter().map(validate_raw_artifact).collect()
}

fn decode_raw_artifact(row: &Row<'_>) -> cw_sqlite::rusqlite::Result<RawArtifactRow> {
    Ok(RawArtifactRow {
        group_id: row.get(0)?,
        artifact_id: row.get(1)?,
        operation_id: row.get(2)?,
        status: row.get(3)?,
        file_name: row.get(4)?,
        original_name: row.get(5)?,
        source_kind: row.get(6)?,
        author: row.get(7)?,
        seat_id: row.get(8)?,
        occupant_generation: row.get(9)?,
        session_id: row.get(10)?,
        import_source_room: row.get(11)?,
        import_source_path: row.get(12)?,
        import_source_seat: row.get(13)?,
        visibility: row.get(14)?,
        opaque_ref: row.get(15)?,
        byte_size: row.get(16)?,
        sha256: row.get(17)?,
        task_ref: row.get(18)?,
        group_revision: row.get(19)?,
        created_at: row.get(20)?,
        published_at: row.get(21)?,
        last_error: row.get(22)?,
    })
}

fn validate_raw_artifact(raw: RawArtifactRow) -> Result<ArtifactRecord, Error> {
    let group_id = GroupId::try_new(raw.group_id)
        .map_err(|_| Failure::HomeCorrupt("invalid group_id in group_artifact".to_owned()))?;
    let artifact_id = ArtifactId::try_new(raw.artifact_id)
        .map_err(|_| Failure::HomeCorrupt("invalid artifact_id in group_artifact".to_owned()))?;
    let operation_id = ArtifactOperationId::try_new(raw.operation_id)
        .map_err(|_| Failure::HomeCorrupt("invalid operation_id in group_artifact".to_owned()))?;
    let status = ArtifactStatus::from_wire(&raw.status).ok_or_else(|| {
        Failure::HomeCorrupt(format!("invalid status in group_artifact: {}", raw.status))
    })?;
    let file_name = ArtifactFileName::try_new(raw.file_name)
        .map_err(|_| Failure::HomeCorrupt("invalid file_name in group_artifact".to_owned()))?;
    let visibility = ArtifactVisibility::from_wire(&raw.visibility).ok_or_else(|| {
        Failure::HomeCorrupt(format!(
            "invalid visibility in group_artifact: {}",
            raw.visibility
        ))
    })?;

    let attribution = match raw.source_kind.as_str() {
        "live_seat" => {
            let seat_id = raw.seat_id.ok_or_else(|| {
                Failure::HomeCorrupt("live_seat artifact missing seat_id".to_owned())
            })?;
            let author = raw.author.ok_or_else(|| {
                Failure::HomeCorrupt("live_seat artifact missing author".to_owned())
            })?;
            if author != seat_id {
                return Err(Failure::HomeCorrupt(
                    "live_seat artifact author does not match seat_id".to_owned(),
                )
                .into());
            }
            let occupant_generation = raw
                .occupant_generation
                .and_then(|val| u64::try_from(val).ok())
                .filter(|val| *val >= 1)
                .ok_or_else(|| {
                    Failure::HomeCorrupt(
                        "live_seat artifact missing valid occupant_generation".to_owned(),
                    )
                })?;
            let session_id = raw
                .session_id
                .map(|value| {
                    SessionId::try_new(value).map_err(|_| {
                        Failure::HomeCorrupt("invalid session_id in group_artifact".to_owned())
                    })
                })
                .transpose()?;
            ArtifactAttribution::VerifiedSeat {
                seat_id,
                occupant_generation,
                session_id,
            }
        }
        "historical_import" => {
            if raw.author.is_some()
                || raw.seat_id.is_some()
                || raw.occupant_generation.is_some()
                || raw.session_id.is_some()
            {
                return Err(Failure::HomeCorrupt(
                    "historical_import artifact must not record fabricated live identities"
                        .to_owned(),
                )
                .into());
            }
            let source_room = raw.import_source_room.ok_or_else(|| {
                Failure::HomeCorrupt("historical_import missing import_source_room".to_owned())
            })?;
            let source_path = raw.import_source_path.ok_or_else(|| {
                Failure::HomeCorrupt("historical_import missing import_source_path".to_owned())
            })?;
            ArtifactAttribution::HistoricalImport {
                source_room,
                source_path,
                source_seat: raw.import_source_seat,
            }
        }
        other => {
            return Err(Failure::HomeCorrupt(format!(
                "invalid source_kind in group_artifact: {other}"
            ))
            .into());
        }
    };

    let byte_size = raw
        .byte_size
        .map(|val| {
            u64::try_from(val).map_err(|_| {
                Failure::HomeCorrupt("negative byte_size in group_artifact".to_owned())
            })
        })
        .transpose()?;
    if let Some(ref digest) = raw.sha256
        && !is_valid_sha256_hex(digest)
    {
        return Err(Failure::HomeCorrupt("invalid sha256 in group_artifact".to_owned()).into());
    }
    let group_revision = raw
        .group_revision
        .map(|val| {
            u64::try_from(val)
                .ok()
                .filter(|rev| *rev >= 1)
                .ok_or_else(|| {
                    Failure::HomeCorrupt("invalid group_revision in group_artifact".to_owned())
                })
        })
        .transpose()?;

    Ok(ArtifactRecord {
        group_id,
        artifact_id,
        operation_id,
        status,
        file_name,
        original_name: raw.original_name,
        attribution,
        visibility,
        opaque_ref: raw.opaque_ref,
        byte_size,
        sha256: raw.sha256,
        task_ref: raw.task_ref,
        group_revision,
        created_at: raw.created_at,
        published_at: raw.published_at,
        last_error: raw.last_error,
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn u64_to_sql_non_negative(value: u64) -> Result<i64, Error> {
    i64::try_from(value)
        .map_err(|_| Failure::ArtifactInvalidInput("integer value exceeds storage range").into())
}

fn u64_to_sql_positive(value: u64) -> Result<i64, Error> {
    if value == 0 {
        return Err(Failure::ArtifactInvalidInput("value must be at least 1").into());
    }
    i64::try_from(value)
        .map_err(|_| Failure::ArtifactInvalidInput("integer value exceeds storage range").into())
}

/// Publish bytes for a historical import with deterministic, retryable identity. The
/// record stays invisible until the import transaction inserts it with its group.
pub(super) fn prepare_import_file(
    root: &Path,
    group_id: &GroupId,
    source_room: &str,
    relative: &str,
    seat: Option<&str>,
    source: &Path,
    at: i64,
) -> Result<ArtifactRecord, Error> {
    let attribution = ArtifactAuthorRequest::HistoricalImport {
        source_room,
        source_path: relative,
        source_seat: seat,
    };
    let visibility = ArtifactVisibility::Handoff;
    let source = ArtifactSource::File {
        path: source,
        file_name: None,
        max_bytes: None,
    };
    let prepared = prepare_source(source, visibility)?;
    let identity = sha256_hex(
        format!(
            "{source_room}/{relative}/{}",
            prepared.sha256.as_deref().unwrap_or_default()
        )
        .as_bytes(),
    );
    let operation_id = ArtifactOperationId::try_new(format!("import-{identity}"))
        .map_err(|_| Failure::ArtifactInvalidInput("invalid import operation identity"))?;
    let request = SaveArtifact {
        group_id,
        operation_id: &operation_id,
        source,
        attribution,
        visibility,
        task_ref: None,
        group_revision: None,
        at,
    };
    validate_save_request(&request)?;
    let artifact_id = ArtifactId::try_new(format!("art-{identity}"))
        .map_err(|_| Failure::ArtifactInvalidInput("invalid historical artifact identity"))?;
    let directory = ensure_private_artifact_dir(root, group_id, &artifact_id)?;
    let destination = directory.join(prepared.file_name.as_str());
    if !cw_fs::inspect_file(&destination).map_err(Failure::from)? {
        default_publish_file(
            &destination,
            prepared
                .bytes
                .as_deref()
                .ok_or(Failure::ArtifactInvalidInput(
                    "historical artifact must have file bytes",
                ))?,
        )?;
    }
    let record = ArtifactRecord {
        group_id: group_id.clone(),
        artifact_id,
        operation_id,
        status: ArtifactStatus::Ready,
        file_name: prepared.file_name,
        original_name: prepared.original_name,
        attribution: to_owned_attribution(attribution),
        visibility,
        opaque_ref: None,
        byte_size: prepared.byte_size,
        sha256: prepared.sha256,
        task_ref: None,
        group_revision: None,
        created_at: at,
        published_at: Some(at),
        last_error: None,
    };
    verify_record_integrity(root, &record, prepared.max_bytes)?;
    Ok(record)
}

pub(super) fn insert_imported_file(
    conn: &Connection,
    record: &ArtifactRecord,
) -> Result<(), Error> {
    let ArtifactAttribution::HistoricalImport {
        source_room,
        source_path,
        source_seat,
    } = &record.attribution
    else {
        return Err(Failure::ArtifactInvalidInput("historical provenance required").into());
    };
    conn.execute(
        "INSERT INTO group_artifact(group_id, artifact_id, operation_id, status, file_name,
            original_name, source_kind, import_source_room, import_source_path,
            import_source_seat, visibility, byte_size, sha256, created_at, published_at)
         VALUES (?1, ?2, ?3, 'ready', ?4, ?5, 'historical_import', ?6, ?7, ?8,
                 ?9, ?10, ?11, ?12, ?12)",
        params![
            record.group_id.as_str(),
            record.artifact_id.as_str(),
            record.operation_id.as_str(),
            record.file_name.as_str(),
            &record.original_name,
            source_room,
            source_path,
            source_seat,
            record.visibility.as_str(),
            record.byte_size.map(u64_to_sql_non_negative).transpose()?,
            record.sha256.as_deref(),
            record.created_at,
        ],
    )
    .map_err(error::sql)?;
    Ok(())
}
