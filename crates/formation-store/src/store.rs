//! Owns the room facade over snapshots, transactions and session pointers and may import
//! contract, driver, error, repository, cw-base, cw-fs and cw-sqlite.

use cw_base::{Error, Kind};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::contract::{
    ArtifactAccess, ArtifactFileName, ArtifactId, ArtifactRecord, ArtifactVerification, CloseGroup,
    CloseGroupMaintenance, CloseGroupOutcome, CompatRoomEntry, GroupId, GroupIdentityRequest,
    HOME_DB_FILENAME, HomeBackupManifest, HomeRestoreReport, HomeWalFileBytes, OpenGroup,
    OpenGroupOutcome, SaveArtifact, SaveArtifactOutcome, SessionId, StoreFormat,
    WalMaintenanceReport, bounded_identifier,
};
use crate::driver::sqlite;
use crate::error::Failure;
use crate::repository::{
    GroupTx, HomeSnapshot, HomeTx, SessionRoute, Snapshot, SnapshotReader, Tx, artifact, group,
    home, room,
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

    /// Open a new versioned group under `rooms_dir`, or idempotently resume a recorded opening
    /// attempt recorded in `attempts_dir`.
    ///
    /// Serializes directory-level opens with a private advisory lock in `attempts_dir`, avoids
    /// duplicating groups on retry (including local ID allocation across crashes or restarts),
    /// rejects conflicting identities and unsupported format versions, and refuses to convert an
    /// existing legacy room in place.
    pub fn open_group(
        rooms_dir: &Path,
        attempts_dir: &Path,
        request: &OpenGroup<'_>,
    ) -> Result<(Self, OpenGroupOutcome), Error> {
        group::validate_requested_format(request.format_version)?;
        let _lock = group::lock_open_dir(attempts_dir)?;
        if let Some(recorded_id) =
            group::read_attempt_pointer(attempts_dir, request.opening_attempt)?
        {
            let store = Self::open(&rooms_dir.join(recorded_id.as_str()))?;
            let outcome = store.write_group(|tx| tx.group().open(request))?;
            return Ok((store, outcome));
        }

        let explicit_id = explicit_group_id(request.identity);
        if cw_fs::inspect_dir(rooms_dir).map_err(Failure::from)?
            && let Some(found) =
                scan_existing_groups(rooms_dir, attempts_dir, request, explicit_id)?
        {
            return Ok(found);
        }

        let target_id = match explicit_id {
            Some(id) => id.clone(),
            None => allocate_unused_local_id(rooms_dir)?,
        };
        if !cw_fs::inspect_dir(rooms_dir).map_err(Failure::from)? {
            cw_fs::create_private_dir(rooms_dir).map_err(Failure::from)?;
            let _ = cw_fs::inspect_dir(rooms_dir).map_err(Failure::from)?;
        }
        let store = Self::create(&rooms_dir.join(target_id.as_str()))?;
        let resolved_identity = match request.identity {
            GroupIdentityRequest::Scribe(id) => GroupIdentityRequest::Scribe(id),
            GroupIdentityRequest::Local(_) => GroupIdentityRequest::Local(Some(&target_id)),
        };
        let resolved = OpenGroup {
            format_version: request.format_version,
            opening_attempt: request.opening_attempt,
            identity: resolved_identity,
            title: request.title,
            actor: request.actor,
            reason: request.reason,
            at: request.at,
            affected_ids: request.affected_ids,
            evidence_refs: request.evidence_refs,
        };
        let outcome = store.write_group(|tx| tx.group().open(&resolved))?;
        group::write_attempt_pointer(attempts_dir, request.opening_attempt, &outcome.record().id)?;
        Ok((store, outcome))
    }

    /// List room directory entries under the supplied rooms root without creating it.
    pub fn room_names(rooms: &Path) -> Result<Vec<String>, Error> {
        cw_fs::list(rooms).map_err(|error| Failure::from(error).into())
    }

    /// Read the room recorded for `session`, if any.
    pub fn session_room(sessions_dir: &Path, session: &SessionId) -> Result<Option<String>, Error> {
        crate::repository::session::read(sessions_dir, session).map_err(Into::into)
    }

    /// Take ownership of `session`'s pointer, creating the sessions directory if absent.
    /// Every pointer write goes through the returned hold.
    ///
    /// # Errors
    /// Busy when another holder keeps the session past the lock deadline.
    pub fn lock_session(sessions_dir: &Path, session: &SessionId) -> Result<SessionRoute, Error> {
        SessionRoute::lock(sessions_dir, session).map_err(Into::into)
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
        Ok(Snapshot { reader })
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
    /// move the write-ahead log into the main file even when nothing was committed. Refuses
    /// stores that have been initialized as versioned groups so legacy writers cannot mutate them.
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
        self.write_raw(|conn| {
            room::fence_legacy_write(conn)?;
            apply(&Tx { conn })
        })
    }

    /// Commit one versioned-group operation atomically; refusals roll it back.
    ///
    /// Refuses stores containing legacy room state before migrating `user_version`, and refuses
    /// stores whose stored group format version is unsupported by this build.
    pub fn write_group<T>(
        &self,
        apply: impl FnOnce(&Tx<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.refuse_legacy_before_write_group()?;
        self.write_raw(|conn| {
            group::verify_supported_format(conn)?;
            apply(&Tx { conn })
        })
    }

    fn refuse_legacy_before_write_group(&self) -> Result<(), Error> {
        let snapshot = match self.read() {
            Ok(snapshot) => snapshot,
            Err(error) if error.kind() == Kind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        match snapshot.group().record()? {
            Some(_) => Ok(()),
            None if snapshot.group().has_legacy_state()? => {
                Err(Failure::LegacyRoomConversionRefused.into())
            }
            None => Ok(()),
        }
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

    /// Preview a single closed room without creating an import or shared database.
    pub fn preview_room_import(
        root: &Path,
        room: &str,
        now: i64,
    ) -> Result<crate::contract::import::ImportPreview, Error> {
        crate::repository::import::preview(root, room, now)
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

    /// Import one frozen source and preserve its original database and private files.
    pub fn import_room(
        &self,
        request: &crate::contract::import::ImportRoom<'_>,
    ) -> Result<crate::contract::import::ImportManifest, Error> {
        crate::repository::import::run(self, request)
    }

    /// Read an imported source through the original compatibility contract.
    pub fn imported_room(
        &self,
        manifest: &crate::contract::import::ImportManifest,
    ) -> Result<Snapshot, Error> {
        crate::repository::import::snapshot(self.root(), manifest)
    }

    /// Restore one imported room into an empty private recovery directory.
    pub fn restore_imported_room(&self, id: &GroupId, destination: &Path) -> Result<(), Error> {
        crate::repository::import::restore(self, id, destination)
    }

    /// Back up `formation.sqlite3` and every ready durable artifact file together into an empty
    /// private `destination` directory against one consistent `manifest.json`.
    pub fn backup_home(&self, destination: &Path, at: i64) -> Result<HomeBackupManifest, Error> {
        artifact::backup_home(self, destination, self.lock_wait, at)
    }

    /// Read-only compatibility classification of one legacy room or interim singleton group under
    /// `<home>/rooms/<room_name>/inbox.sqlite3` without modifying it.
    pub fn compat_room(&self, room_name: &str) -> Result<StoreFormat, Error> {
        let snapshot = self.compat_room_snapshot(room_name)?;
        snapshot.group().store_format()
    }

    /// Open a read-only compatibility snapshot of one legacy room or interim singleton group under
    /// `<home>/rooms/<room_name>/inbox.sqlite3` without migrating or modifying it.
    pub fn compat_room_snapshot(&self, room_name: &str) -> Result<Snapshot, Error> {
        if !bounded_identifier(room_name) {
            return Err(Failure::InvalidHomePath("room name must be a valid identifier").into());
        }
        let rooms_dir = self.root.join("rooms");
        if !cw_fs::inspect_dir(&rooms_dir).map_err(Failure::from)? {
            return Err(Failure::RoomNotFound(rooms_dir.join(room_name)).into());
        }
        let room_root = rooms_dir.join(room_name);
        Store::open(&room_root)?.read_compat()
    }

    /// Discover and classify all legacy rooms and interim singleton groups under `<home>/rooms/`
    /// in read-only mode without creating or modifying any files.
    pub fn compat_rooms(&self) -> Result<Vec<CompatRoomEntry>, Error> {
        let rooms_dir = self.root.join("rooms");
        if !cw_fs::inspect_dir(&rooms_dir).map_err(Failure::from)? {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for name in cw_fs::list(&rooms_dir).map_err(Failure::from)? {
            if !bounded_identifier(&name) {
                return Err(Failure::InvalidHomePath(
                    "rooms directory contains an invalid room name",
                )
                .into());
            }
            let candidate_root = rooms_dir.join(&name);
            if !cw_fs::inspect_dir(&candidate_root).map_err(Failure::from)? {
                continue;
            }
            if !cw_fs::inspect_file(&candidate_root.join("inbox.sqlite3")).map_err(Failure::from)? {
                continue;
            }
            let format = self.compat_room(&name)?;
            entries.push(CompatRoomEntry { name, format });
        }
        Ok(entries)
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

fn explicit_group_id(identity: GroupIdentityRequest<'_>) -> Option<&GroupId> {
    match identity {
        GroupIdentityRequest::Scribe(id) | GroupIdentityRequest::Local(Some(id)) => Some(id),
        GroupIdentityRequest::Local(None) => None,
    }
}

fn scan_existing_groups(
    rooms_dir: &Path,
    attempts_dir: &Path,
    request: &OpenGroup<'_>,
    explicit_id: Option<&GroupId>,
) -> Result<Option<(Store, OpenGroupOutcome)>, Error> {
    for name in cw_fs::list(rooms_dir).map_err(Failure::from)? {
        let candidate_root = rooms_dir.join(&name);
        if !cw_fs::inspect_dir(&candidate_root).map_err(Failure::from)? {
            continue;
        }
        if !cw_fs::inspect_file(&candidate_root.join("inbox.sqlite3")).map_err(Failure::from)? {
            continue;
        }
        let store = Store::open(&candidate_root)?;
        let snapshot = match store.read() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                if explicit_id.is_some_and(|id| id.as_str() == name)
                    || error.kind() == Kind::Incompatible
                {
                    return Err(error);
                }
                continue;
            }
        };
        match snapshot.group().record() {
            Ok(Some(existing)) => {
                if existing.opening_attempt == *request.opening_attempt {
                    drop(snapshot);
                    let outcome = store.write_group(|tx| tx.group().open(request))?;
                    group::write_attempt_pointer(
                        attempts_dir,
                        request.opening_attempt,
                        &outcome.record().id,
                    )?;
                    return Ok(Some((store, outcome)));
                }
                if explicit_id.is_some_and(|id| *id == existing.id || id.as_str() == name) {
                    return Err(Failure::GroupIdentityConflict(
                        "group id already belongs to another opening attempt",
                    )
                    .into());
                }
            }
            Ok(None) => {
                if explicit_id.is_some_and(|id| id.as_str() == name)
                    && snapshot.group().has_legacy_state()?
                {
                    return Err(Failure::LegacyRoomConversionRefused.into());
                }
            }
            Err(error) => {
                if explicit_id.is_some_and(|id| id.as_str() == name)
                    || error.kind() == Kind::Incompatible
                {
                    return Err(error);
                }
            }
        }
    }
    Ok(None)
}

fn allocate_unused_local_id(rooms_dir: &Path) -> Result<GroupId, Error> {
    loop {
        let candidate = group::allocate_local_id()?;
        let candidate_root = rooms_dir.join(candidate.as_str());
        if !cw_fs::inspect_dir(&candidate_root).map_err(Failure::from)? {
            return Ok(candidate);
        }
    }
}
