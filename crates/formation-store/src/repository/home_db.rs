//! Where one home database is and how to open its snapshots and transactions. `HomeStore` is the
//! public facade over it; repositories that span more than one transaction take it directly.

use cw_base::Error;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::contract::HOME_DB_FILENAME;
use crate::driver::sqlite;
use crate::error::Failure;
use crate::repository::{HomeSnapshot, HomeTx, home};

pub(crate) const DEFAULT_HOME_LOCK_WAIT: Duration = Duration::from_secs(5);

/// A handle on one private home. It holds no open connection.
pub(crate) struct HomeDb {
    root: PathBuf,
    lock_wait: Duration,
}

impl HomeDb {
    /// Bind to an existing private home database without creating or modifying files.
    pub(crate) fn open(root: &Path) -> Result<Self, Error> {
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

    /// Bind to a private home, creating its owner-only directory when absent.
    pub(crate) fn create(root: &Path) -> Result<Self, Error> {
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

    pub(crate) fn lock_wait(&self) -> Duration {
        self.lock_wait
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn db_path(&self) -> PathBuf {
        self.root.join(HOME_DB_FILENAME)
    }

    /// The database, not yet opened, with this handle's lock wait.
    pub(crate) fn sqlite(&self) -> cw_sqlite::Db {
        sqlite::open_home(&self.root, self.lock_wait)
    }

    /// Check the schema version without creating or modifying any file.
    pub(crate) fn preflight(&self) -> Result<(), Error> {
        self.sqlite()
            .preflight()
            .map_err(|error| Failure::from(error).into())
    }

    /// Open one committed read-only snapshot.
    pub(crate) fn read(&self) -> Result<HomeSnapshot, Error> {
        let reader = self.sqlite().read().map_err(Failure::from)?;
        let _ = home::verify_home_format(&reader, reader.version())?;
        Ok(HomeSnapshot { reader })
    }

    /// Commit one atomic write transaction; refusals roll it back.
    pub(crate) fn write<T>(
        &self,
        apply: impl FnOnce(&HomeTx<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        struct Abort(Error);
        impl From<cw_sqlite::Error> for Abort {
            fn from(error: cw_sqlite::Error) -> Self {
                Self(Failure::from(error).into())
            }
        }
        self.sqlite()
            .write(|conn| {
                home::verify_home_table_format(conn).map_err(Abort)?;
                apply(&HomeTx { conn }).map_err(Abort)
            })
            .map_err(|error| error.0)
    }

    pub(crate) fn set_lock_wait(&mut self, wait: Duration) {
        self.lock_wait = wait;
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
