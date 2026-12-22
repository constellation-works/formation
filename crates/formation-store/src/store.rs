//! Owns the room facade over snapshots and transactions and may import contract, driver, error,
//! repository, cw-base, cw-fs and cw-sqlite.

use cw_base::Error;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::contract::{
    ArtifactAccess, ArtifactFileName, ArtifactId, ArtifactRecord, ArtifactVerification, CloseGroup,
    CloseGroupMaintenance, CloseGroupOutcome, GroupId, HOME_DB_FILENAME, HomeBackupManifest,
    HomeRestoreReport, HomeWalFileBytes, OpenGroup, OpenGroupOutcome, SaveArtifact,
    SaveArtifactOutcome, WalMaintenanceReport,
};
use crate::driver::sqlite;
use crate::error::Failure;
use crate::repository::{
    GroupTx, HomeSnapshot, HomeTx, Snapshot, SnapshotReader, Tx, artifact, group, home,
};

const DEFAULT_HOME_LOCK_WAIT: Duration = Duration::from_secs(5);

/// A private, same-user local room or versioned group store.
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// Bind to an existing private room without creating files.
    pub fn open(root: &Path) -> Result<Self, Error> {
        if !cw_fs::inspect_dir(root).map_err(Failure::from)? {
            return Err(Failure::RoomNotFound(root.to_owned()).into());
        }
        if !cw_fs::inspect_file(&root.join("inbox.sqlite3")).map_err(Failure::from)? {
            return Err(Failure::RoomNotFound(root.to_owned()).into());
        }
        Ok(Self {
            root: root.to_owned(),
        })
    }

    /// Open an existing private room or create it with owner-only permissions.
    pub fn create(root: &Path) -> Result<Self, Error> {
        if !cw_fs::inspect_dir(root).map_err(Failure::from)? {
            cw_fs::create_private_dir(root).map_err(Failure::from)?;
            let _ = cw_fs::inspect_dir(root).map_err(Failure::from)?;
        }
        Ok(Self {
            root: root.to_owned(),
        })
    }

    /// List room directory entries under the supplied rooms root without creating it.
    pub fn room_names(rooms: &Path) -> Result<Vec<String>, Error> {
        cw_fs::list(rooms).map_err(|error| Failure::from(error).into())
    }

    /// Create the seat's private folder in this room if missing and return its absolute path.
    ///
    /// The seat name must already be a valid identifier. Existing contents are never touched.
    pub fn seat_dir(&self, seat: &str) -> Result<PathBuf, Error> {
        crate::repository::seat_dir::ensure(&self.root, seat).map_err(Into::into)
    }

    /// Open one committed snapshot.
    pub fn read(&self) -> Result<Snapshot, Error> {
        let reader = sqlite::open(&self.root).read().map_err(Failure::from)?;
        Ok(Snapshot {
            reader: SnapshotReader::Room(reader),
        })
    }

    /// Open one committed snapshot without creating or updating WAL sidecars.
    pub fn read_strict(&self) -> Result<Snapshot, Error> {
        let reader = sqlite::open(&self.root)
            .read_strict()
            .map_err(Failure::from)?;
        Ok(Snapshot {
            reader: SnapshotReader::Room(reader),
        })
    }

    /// Open one committed read-only compatibility snapshot without migrating it.
    ///
    /// A clean close removes the write-ahead log and its index, and the main file then holds every
    /// row. Such a room is read from that file alone, because an ordinary read would create both
    /// again. With a log beside it, the ordinary reader sees the rows that only the log holds.
    ///
    /// # Errors
    /// Refuses a store that holds a group record. Only unreleased builds wrote one there.
    pub fn read_compat(&self) -> Result<Snapshot, Error> {
        let db = sqlite::open(&self.root);
        let reader = match db.read_strict() {
            Ok(reader) => SnapshotReader::Room(reader),
            Err(cw_sqlite::Error::WalUnavailable { missing, .. })
                if missing
                    .iter()
                    .any(|path| path.ends_with("inbox.sqlite3-wal")) =>
            {
                // Refuses a newer schema, a rollback journal and a file others can write.
                db.preflight().map_err(Failure::from)?;
                let conn = sqlite::open_immutable(&self.root.join("inbox.sqlite3"))?;
                let version = conn
                    .pragma_query_value(None, "user_version", |row| row.get(0))
                    .map_err(crate::error::sql)?;
                SnapshotReader::Archive {
                    conn: Box::new(conn),
                    version,
                }
            }
            Err(cw_sqlite::Error::WalUnavailable { .. }) => {
                SnapshotReader::Room(db.read().map_err(Failure::from)?)
            }
            Err(error) => return Err(Failure::from(error).into()),
        };
        let snapshot = Snapshot { reader };
        snapshot.refuse_interim_group()?;
        Ok(snapshot)
    }

    /// Whether this room is closed. Creates and changes no file when the sidecars are intact.
    pub fn is_closed(&self) -> Result<bool, Error> {
        Ok(self.read_compat()?.closure()?.is_some())
    }

    /// Refuse a closed room. A room not created yet, or one the reader refuses, passes: it is the
    /// writer's to create or report.
    pub fn require_open(&self) -> Result<(), Error> {
        if matches!(self.is_closed(), Ok(true)) {
            return Err(Failure::RoomClosed.into());
        }
        Ok(())
    }

    /// Commit one legacy room operation atomically; application refusals roll it back.
    ///
    /// Refuses a closed room before it opens the database for writing: closing a writer can
    /// move the write-ahead log into the main file even when nothing was committed.
    pub fn write<T>(&self, apply: impl FnOnce(&Tx<'_>) -> Result<T, Error>) -> Result<T, Error> {
        self.require_open()?;
        self.write_closing(|tx| {
            if tx.closure()?.is_some() {
                return Err(Failure::RoomClosed.into());
            }
            apply(tx)
        })
    }

    /// Commit the operation that closes this room, or the audit of a committed operation.
    ///
    /// Unlike [`Store::write`], it accepts a closed room. Every other writer uses `write`.
    pub fn write_closing<T>(
        &self,
        apply: impl FnOnce(&Tx<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.write_raw(|conn| apply(&Tx { conn }))
    }

    fn write_raw<T>(
        &self,
        apply: impl FnOnce(&cw_sqlite::rusqlite::Connection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        struct Abort(Error);
        impl From<cw_sqlite::Error> for Abort {
            fn from(error: cw_sqlite::Error) -> Self {
                Self(Failure::from(error).into())
            }
        }
        sqlite::open(&self.root)
            .write(|conn| apply(conn).map_err(Abort))
            .map_err(|error| error.0)
    }
}

/// A private, same-user Formation home backed by one versioned `formation.sqlite3` database.
pub struct HomeStore {
    root: PathBuf,
    lock_wait: Duration,
}

impl HomeStore {
    /// Bind to an existing private Formation home store without creating or modifying files.
    pub fn open(root: &Path) -> Result<Self, Error> {
        validate_home_root(root)?;
        if !cw_fs::inspect_dir(root).map_err(Failure::from)? {
            return Err(Failure::HomeNotFound(root.to_owned()).into());
        }
        if !cw_fs::inspect_file(&root.join(HOME_DB_FILENAME)).map_err(Failure::from)? {
            return Err(Failure::HomeNotFound(root.to_owned()).into());
        }
        Ok(Self {
            root: root.to_owned(),
            lock_wait: DEFAULT_HOME_LOCK_WAIT,
        })
    }

    /// Open an existing private Formation home or create its directory with owner-only (`0700`)
    /// permissions.
    ///
    /// Rejects invalid paths, symlinks, non-directories, foreign owners and group/other-accessible
    /// entries. Never creates room databases or attempt pointer files.
    pub fn create(root: &Path) -> Result<Self, Error> {
        validate_home_root(root)?;
        if !cw_fs::inspect_dir(root).map_err(Failure::from)? {
            cw_fs::create_private_dir(root).map_err(Failure::from)?;
            let _ = cw_fs::inspect_dir(root).map_err(Failure::from)?;
        }
        let _ = cw_fs::inspect_file(&root.join(HOME_DB_FILENAME)).map_err(Failure::from)?;
        Ok(Self {
            root: root.to_owned(),
            lock_wait: DEFAULT_HOME_LOCK_WAIT,
        })
    }

    /// Restore a Formation home database and its durable artifact files from a single consistent
    /// backup manifest in `backup_dir` into an empty `destination` directory, verifying every
    /// checksum and restored reference before returning.
    pub fn restore_home(backup_dir: &Path, destination: &Path) -> Result<HomeRestoreReport, Error> {
        artifact::restore_home(backup_dir, destination, DEFAULT_HOME_LOCK_WAIT)
    }

    /// Override the bounded SQLite write-lock wait duration on this handle.
    #[must_use]
    pub fn with_lock_wait(mut self, wait: Duration) -> Self {
        self.lock_wait = wait;
        self
    }

    /// The Formation home directory backing this store.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path to `formation.sqlite3` inside this home.
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.root.join(HOME_DB_FILENAME)
    }

    /// Check whether `formation.sqlite3` has a compatible schema version without creating or
    /// modifying any file.
    pub fn preflight(&self) -> Result<(), Error> {
        sqlite::open_home(&self.root, self.lock_wait)
            .preflight()
            .map_err(|error| Failure::from(error).into())
    }

    /// Run `PRAGMA quick_check` on `formation.sqlite3` through a read-only connection.
    pub fn check(&self) -> Result<(), Error> {
        sqlite::open_home(&self.root, self.lock_wait)
            .check()
            .map_err(|error| Failure::from(error).into())
    }

    /// Observe the byte sizes of `formation.sqlite3` and its `-wal` / `-shm` sidecar files
    /// without opening file descriptors or disturbing SQLite locks.
    pub fn wal_file_bytes(&self) -> Result<HomeWalFileBytes, Error> {
        home::wal_file_bytes(&self.root)
    }

    /// Run a bounded non-blocking `PASSIVE` WAL checkpoint against `formation.sqlite3`, deferring
    /// safely on contention and preserving `synchronous=FULL`, read-only access and sidecars.
    pub fn maintain_wal_passive(&self, lock_wait: Duration) -> Result<WalMaintenanceReport, Error> {
        home::maintain_wal_passive(&self.root, lock_wait)
    }

    /// When the home is idle and `-wal` is at least `min_wal_bytes`, run a bounded `TRUNCATE`
    /// checkpoint through `cw-sqlite` to reclaim allocated WAL space without deleting sidecars.
    ///
    /// Defers safely on active readers or writers and preserves `synchronous=FULL`, committed
    /// rows and read-only access.
    pub fn reclaim_idle_wal(
        &self,
        min_wal_bytes: u64,
        lock_wait: Duration,
    ) -> Result<WalMaintenanceReport, Error> {
        home::reclaim_idle_wal(&self.root, min_wal_bytes, lock_wait)
    }

    /// Open a new versioned group in `formation.sqlite3` or idempotently resume a matching
    /// opening attempt inside one atomic write transaction.
    ///
    /// Allocates local group IDs inside the transaction, creates no room databases or attempt
    /// pointer files, and rejects conflicting identities, conflicting plans and unsupported
    /// format versions without leaving partial rows.
    pub fn open_group(&self, request: &OpenGroup<'_>) -> Result<OpenGroupOutcome, Error> {
        group::validate_requested_format(request.format_version)?;
        self.write(|tx| tx.groups().open(request))
    }

    /// Record final closure of group `id` in one short write transaction, then attempt bounded
    /// non-blocking passive WAL maintenance outside the transaction.
    ///
    /// Never runs a blocking `TRUNCATE` checkpoint during group close, never stalls concurrent
    /// writers in other groups, and never invalidates a committed close when maintenance defers
    /// on contention.
    pub fn close_group(
        &self,
        id: &GroupId,
        change: &CloseGroup<'_>,
        maintenance_wait: Duration,
    ) -> Result<CloseGroupOutcome, Error> {
        let record = self.write(|tx| tx.groups().close(id, change))?;
        let maintenance = match self.maintain_wal_passive(maintenance_wait) {
            Ok(report) => CloseGroupMaintenance::Attempted(report),
            Err(error) => CloseGroupMaintenance::Skipped(error.to_string()),
        };
        Ok(CloseGroupOutcome {
            record,
            maintenance,
        })
    }

    /// Open one committed read-only snapshot of `formation.sqlite3`.
    pub fn read(&self) -> Result<HomeSnapshot, Error> {
        let reader = sqlite::open_home(&self.root, self.lock_wait)
            .read()
            .map_err(Failure::from)?;
        let _ = home::verify_home_format(&reader, reader.version())?;
        Ok(HomeSnapshot { reader })
    }

    /// Open one committed read-only snapshot without creating or updating WAL sidecars.
    pub fn read_strict(&self) -> Result<HomeSnapshot, Error> {
        let reader = sqlite::open_home(&self.root, self.lock_wait)
            .read_strict()
            .map_err(Failure::from)?;
        let _ = home::verify_home_format(&reader, reader.version())?;
        Ok(HomeSnapshot { reader })
    }

    /// Open one committed read-only snapshot, avoiding WAL sidecar writes when possible.
    pub fn read_compat(&self) -> Result<HomeSnapshot, Error> {
        let db = sqlite::open_home(&self.root, self.lock_wait);
        let reader = match db.read_strict() {
            Ok(reader) => reader,
            Err(cw_sqlite::Error::WalUnavailable { .. }) => db.read().map_err(Failure::from)?,
            Err(error) => return Err(Failure::from(error).into()),
        };
        let _ = home::verify_home_format(&reader, reader.version())?;
        Ok(HomeSnapshot { reader })
    }

    /// Commit one atomic write transaction against `formation.sqlite3`; refusals roll it back.
    pub fn write<T>(
        &self,
        apply: impl FnOnce(&HomeTx<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        struct Abort(Error);
        impl From<cw_sqlite::Error> for Abort {
            fn from(error: cw_sqlite::Error) -> Self {
                Self(Failure::from(error).into())
            }
        }
        sqlite::open_home(&self.root, self.lock_wait)
            .write(|conn| {
                home::verify_home_table_format(conn).map_err(Abort)?;
                apply(&HomeTx { conn }).map_err(Abort)
            })
            .map_err(|error| error.0)
    }

    /// Run `apply` while holding the advisory start lock of `seat` in group `id`, so one run at a
    /// time sends that seat's host requests. The kernel releases the lock if the holder dies.
    ///
    /// # Errors
    /// Busy with `start_in_flight` when another run holds the seat, naming the holder when
    /// available. Otherwise returns the result of `apply`.
    pub fn hold_seat_start<T>(
        &self,
        id: &GroupId,
        seat: &str,
        apply: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        crate::repository::start_hold::hold(&self.root, id, seat, apply)
    }

    /// Commit one atomic write transaction permanently scoped to a single non-closed group;
    /// refusals roll it back without exposing any other group's handle.
    pub fn write_group<T>(
        &self,
        id: &GroupId,
        apply: impl FnOnce(&GroupTx<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.write(|tx| {
            let group = tx.group(id)?;
            apply(&group)
        })
    }

    /// Persist an immutable verification artifact (or restricted external reference) for a group.
    ///
    /// Lazily creates `<home>/groups/<group_id>/artifacts/<artifact_id>/` on the first file-backed
    /// save only. Records a pending intent in `formation.sqlite3`, stages and atomically publishes
    /// a private owner-read-only (`0400`) copy outside SQLite write locks, verifies the read-back
    /// byte count and SHA-256, and marks the record ready only after verification succeeds.
    pub fn save_artifact(&self, request: &SaveArtifact<'_>) -> Result<SaveArtifactOutcome, Error> {
        artifact::save(self, request)
    }

    /// Save evidence only while the group remains at the artifact's stated revision.
    pub fn save_artifact_at_revision(
        &self,
        request: &SaveArtifact<'_>,
        revision: u64,
    ) -> Result<SaveArtifactOutcome, Error> {
        artifact::save_with_revision(self, request, Some(revision))
    }

    /// Write and verify evidence at `revision` without making it ready. Publish the returned
    /// record with [`HomeTx::publish_staged_artifact`] in the transaction that cites it.
    pub fn stage_artifact_at_revision(
        &self,
        request: &SaveArtifact<'_>,
        revision: u64,
    ) -> Result<ArtifactRecord, Error> {
        artifact::stage(self, request, revision)
    }

    /// Verify one persisted artifact's caller authorization, visibility, private permissions,
    /// regular-file status, byte size and SHA-256 digest.
    pub fn verify_artifact(
        &self,
        group_id: &GroupId,
        artifact_id: &ArtifactId,
        access: ArtifactAccess<'_>,
    ) -> Result<ArtifactVerification, Error> {
        artifact::verify(self, group_id, artifact_id, access)
    }

    /// Verify every ready artifact in `group_id` visible to `access`.
    pub fn verify_group_artifacts(
        &self,
        group_id: &GroupId,
        access: ArtifactAccess<'_>,
    ) -> Result<Vec<ArtifactVerification>, Error> {
        artifact::verify_group(self, group_id, access)
    }

    /// Read and verify the private bytes of one file-backed artifact after enforcing `access` and
    /// visibility rules. Refuses restricted external references and missing or tampered files.
    pub fn read_artifact_bytes(
        &self,
        group_id: &GroupId,
        artifact_id: &ArtifactId,
        access: ArtifactAccess<'_>,
    ) -> Result<(ArtifactRecord, Vec<u8>), Error> {
        artifact::read_bytes(self, group_id, artifact_id, access)
    }

    /// Whether the group's folder holds anything but empty directories.
    pub fn has_saved_files(&self, group_id: &GroupId) -> Result<bool, Error> {
        crate::repository::scaffold::holds_files(&self.root.join("groups").join(group_id.as_str()))
    }

    /// Compute the canonical private path of a file-backed artifact under
    /// `<home>/groups/<group_id>/artifacts/<artifact_id>/<file_name>`.
    #[must_use]
    pub fn artifact_path(
        &self,
        group_id: &GroupId,
        artifact_id: &ArtifactId,
        file_name: &ArtifactFileName,
    ) -> PathBuf {
        artifact::artifact_file_path(&self.root, group_id, artifact_id, file_name)
    }

    /// Back up `formation.sqlite3` and every ready durable artifact file together into an empty
    /// private `destination` directory against one consistent `manifest.json`.
    pub fn backup_home(&self, destination: &Path, at: i64) -> Result<HomeBackupManifest, Error> {
        artifact::backup_home(self, destination, self.lock_wait, at)
    }
}

fn validate_home_root(root: &Path) -> Result<(), Error> {
    if root.as_os_str().is_empty() {
        return Err(Failure::InvalidHomePath("path must not be empty").into());
    }
    let Some(text) = root.to_str() else {
        return Err(Failure::InvalidHomePath("path must be valid UTF-8").into());
    };
    if text.bytes().any(|byte| byte == 0) {
        return Err(Failure::InvalidHomePath("path must not contain NUL bytes").into());
    }
    if root
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(
            Failure::InvalidHomePath("path must not contain parent directory traversal").into(),
        );
    }
    if !root.is_absolute() {
        return Err(Failure::InvalidHomePath("path must be absolute").into());
    }
    Ok(())
}
