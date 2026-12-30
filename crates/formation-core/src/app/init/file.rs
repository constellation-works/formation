//! Reconcile one owned file with the payload, preserving anything `init` does not own.

use cw_base::Error;
use formation_store::scaffold::{self, Entry};
use std::collections::BTreeMap;
use std::path::Path;

use super::receipt::digest;
use super::uninstall::Command;
use super::{Item, Status};

/// Mode for a file `init` writes.
pub(super) const FILE_MODE: u32 = 0o644;

/// Mode for a script `init` writes.
pub(super) const SCRIPT_MODE: u32 = 0o755;

/// Write `bytes` at `path` unless the file there is the user's.
///
/// `root` is the provider directory whose missing subdirectories may be created. `owned` is the
/// digest recorded when `init` last wrote the file; `after` receives the digest to record now.
pub(super) fn place(
    root: &Path,
    path: &Path,
    bytes: &[u8],
    mode: u32,
    owned: Option<&String>,
    after: &mut BTreeMap<String, String>,
) -> Result<Item, Error> {
    let key = key(path);
    let (status, detail) = match scaffold::inspect(path)? {
        Entry::Missing => {
            if let Some(parent) = path.parent() {
                scaffold::ensure_dir(root, parent)?;
            }
            scaffold::write(path, bytes, mode)?;
            after.insert(key, digest(bytes));
            (Status::Created, None)
        }
        Entry::File {
            bytes: current,
            mode: current_mode,
        } => {
            if current == bytes {
                if owned == Some(&digest(&current)) && current_mode != mode && mode == SCRIPT_MODE {
                    scaffold::write(path, bytes, mode)?;
                    after.insert(key, digest(bytes));
                    (Status::Updated, None)
                } else {
                    if let Some(owned) = owned {
                        after.insert(key, owned.clone());
                    }
                    (Status::Unchanged, None)
                }
            } else if owned == Some(&digest(&current)) {
                scaffold::write(path, bytes, mode)?;
                after.insert(key, digest(bytes));
                (Status::Updated, None)
            } else if let Some(owned) = owned {
                after.insert(key, owned.clone());
                (
                    Status::Preserved,
                    Some("edited since formation init wrote it"),
                )
            } else {
                (Status::Preserved, Some("not written by formation init"))
            }
        }
        Entry::Link => (Status::Preserved, Some("a symbolic link")),
        Entry::Dir | Entry::Other => (Status::Preserved, Some("not a regular file")),
    };
    Ok(Item {
        path: path.to_path_buf(),
        status,
        detail: detail.map(str::to_owned),
    })
}

/// Retire a file an earlier `init` wrote, if unedited.
pub(super) fn retire(path: &Path, owned: &str, command: Command) -> Result<Option<Item>, Error> {
    let (status, detail) = match scaffold::inspect(path)? {
        Entry::Missing => return Ok(None),
        Entry::File { bytes, .. } if digest(&bytes) == owned => {
            if command == Command::Preview {
                (Status::WouldRemove, None)
            } else {
                scaffold::remove(path)?;
                if let Some(parent) = path.parent() {
                    scaffold::remove_empty_dir(parent)?;
                }
                (Status::Removed, None)
            }
        }
        Entry::File { .. } | Entry::Link | Entry::Dir | Entry::Other => (
            Status::Preserved,
            Some("changed since formation init wrote it"),
        ),
    };
    Ok(Some(Item {
        path: path.to_path_buf(),
        status,
        detail: detail.map(str::to_owned),
    }))
}

/// The receipt key for `path`.
pub(super) fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
