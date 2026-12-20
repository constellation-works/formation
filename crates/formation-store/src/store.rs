//! Owns the room facade over snapshots, transactions and session pointers and may import
//! contract, driver, error, repository, cw-base, cw-fs and cw-sqlite.

use cw_base::{Error, Kind};
use std::path::{Path, PathBuf};

use crate::contract::{GroupId, GroupIdentityRequest, OpenGroup, OpenGroupOutcome, SessionId};
use crate::driver::sqlite;
use crate::error::Failure;
use crate::repository::{SessionRoute, Snapshot, Tx, group, room};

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
        Ok(Snapshot {
            reader: sqlite::open(&self.root).read().map_err(Failure::from)?,
        })
    }

    /// Open one committed snapshot without creating or updating WAL sidecars.
    pub fn read_strict(&self) -> Result<Snapshot, Error> {
        Ok(Snapshot {
            reader: sqlite::open(&self.root)
                .read_strict()
                .map_err(Failure::from)?,
        })
    }

    /// Commit one legacy room operation atomically; application refusals roll it back.
    ///
    /// Refuses stores that have been initialized as versioned groups so legacy writers cannot
    /// mutate them.
    pub fn write<T>(&self, apply: impl FnOnce(&Tx<'_>) -> Result<T, Error>) -> Result<T, Error> {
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
