//! Files `formation init` writes into provider configuration directories, and the executable
//! `formation update` replaces.
//!
//! The kit's `cw_fs` serves Formation's private data directory: it refuses any file or
//! directory open to group or other permission bits. Provider directories such as
//! `~/.claude`, `~/.codex` and `~/.agents/skills` are the user's shared configuration and
//! commonly `0755`/`0644`, so this module operates there (and on the executable during
//! `formation update`, source files for `artifact`, and `close_fence_config`) under per-function
//! rules rather than one uniform check:
//!
//! - Write bits (`0o022`): [`inspect`] refuses regular files and directories writable by group or
//!   other users ([`Entry::Other`] is returned before the mode check). [`read_owned`] validates
//!   parent and file against symlinks, foreign ownership and `0o022` write bits (via `cw_fs`),
//!   allowing operator-owned readable modes such as `0755`/`0644`. `file_len` checks via
//!   `cw_fs::inspect_file` and `lstat` alone (refusing symlinks, non-regular entries, foreign
//!   owners and group/other permission bits). [`close_fence_config`] resolves `/etc` via
//!   [`canonical`] and checks protected ancestors and both files for owner and no `0o022` write
//!   bits before calling [`is_executable`] and [`read`] (refused on non-Unix).
//!   [`peek`], [`read`] and [`read_for_replace`] make no `0o022` write-bit check.
//!   [`resolve_root`] and [`resolve_dir`] also make no `0o022` write-bit check; they only resolve
//!   paths, leaving mode checks to callers such as `init`.
//! - Symbolic links: [`canonical`], [`is_executable`], [`chmod`], and [`write()`]'s mode-setting
//!   step (`set_mode`, via `std::fs::set_permissions`) follow links; [`remove_empty_dir`] lists
//!   through `std::fs::read_dir`. [`inspect`], [`peek`] and [`read`] check `symlink_metadata`
//!   (`lstat`) and then call `File::open` by path without rechecking file identity, so a swap in
//!   that window is followed (requiring write access to the parent directory). [`read_for_replace`]
//!   (Unix only) and [`read_owned`] on the shared-mode path recheck file identity across open and
//!   read. [`create_new`], [`create_file`], [`durable_replace`] and [`remove`] do not follow a
//!   link at the destination. [`resolve_root`] follows links for ancestors and `..` traversals via
//!   `metadata` and [`canonical`] but appends the final component unresolved, preserving
//!   final-link refusal; [`resolve_dir`] follows a link at the directory itself the same way. Both
//!   refuse a non-leading `.` after anything but a real directory (`lstat`, never following the
//!   link), so `.` never dereferences a final symlink root.
//!
//! Durable replacement still goes through `cw_fs::write_atomic`; new directories through
//! `cw_fs::create_private_dir`.
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the scaffold adapter owns provider configuration directories, which cw_fs refuses"
)]

use cw_base::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::error::Failure;

/// Largest provider file `formation init` reads or merges.
const READ_CAP: u64 = 4 * 1024 * 1024;

/// How long init and update wait for another run's lock.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// What a scaffold path holds now.
#[derive(Debug, PartialEq, Eq)]
pub enum Entry {
    /// Nothing exists at the path.
    Missing,
    /// A regular file, its bytes and permission bits.
    File {
        /// The file's contents.
        bytes: Vec<u8>,
        /// The permission bits (`0o777` mask); `0o600` on hosts without them.
        mode: u32,
    },
    /// A directory.
    Dir,
    /// A symbolic link observed at `lstat`, not followed by [`inspect`] or [`peek`].
    Link,
    /// A FIFO, socket or device.
    Other,
}

/// Result of probing one `PATH` directory for an executable without running it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustedExecutable {
    /// Found an executable regular file in a non-world-writable directory whose target and
    /// canonical parent directory are also not world-writable.
    Candidate(PathBuf),
    /// The directory itself is world-writable, or `dir/program` exists as a world-writable
    /// executable or points into a world-writable parent directory, so a launcher's unfiltered
    /// `PATH` lookup may resolve an untrusted target here.
    Untrusted,
    /// The directory is not world-writable (or absent) and contains no executable `program`.
    Absent,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum OwnedFile {
    Missing,
    Private,
    Readable,
}

/// Leading prefix/root metadata extracted from `Path::components()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RawRoot {
    /// Byte length of the leading `Component::Prefix`, or `0` when absent.
    pub(super) prefix_len: usize,
    /// Whether `Component::RootDir` followed the prefix (or started the path).
    pub(super) has_root: bool,
    /// Whether the prefix is verbatim (`\\?\...`), where only `\` is a separator.
    pub(super) verbatim: bool,
}

/// Platform-neutral view of a leading `Path::components()` item for raw-segment alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeadingComponent {
    Prefix { len: usize, verbatim: bool },
    RootDir,
    CurDir,
    ParentDir,
    Normal,
}

impl LeadingComponent {
    fn from_component(component: Component<'_>) -> Self {
        match component {
            Component::Prefix(prefix) => Self::Prefix {
                len: prefix.as_os_str().as_encoded_bytes().len(),
                verbatim: prefix.kind().is_verbatim(),
            },
            Component::RootDir => Self::RootDir,
            Component::CurDir => Self::CurDir,
            Component::ParentDir => Self::ParentDir,
            Component::Normal(_) => Self::Normal,
        }
    }
}

/// An exclusive hold on `formation init` for one Formation home.
pub struct ScaffoldLock {
    _lock: cw_fs::Lock,
}

/// The destination and file version observed while reading the executable.
pub struct ReplacementTarget<'a> {
    path: &'a Path,
    metadata: Metadata,
    // Keep the inode alive through commit even if the path stops naming it.
    _file: File,
}

/// Inspect `path` without following a link observed at `lstat`. A regular file is opened by path
/// after `lstat` (without rechecking file identity) and read up to 4 MiB.
///
/// # Errors
/// Refused when a regular file or directory is writable by group or other users (`Entry::Other`
/// is returned before the mode check), or when a regular file is larger than the cap; I/O when
/// it cannot be inspected or read.
pub fn inspect(path: &Path) -> Result<Entry, Error> {
    inspect_entry(path, true)
}

/// Inspect `path` like [`inspect`], but without refusing an entry writable by group or other
/// users. For a file `init` only reads to detect something and never writes, such as a
/// provider's plugin registry, which the provider creates under its own umask.
///
/// # Errors
/// Refused when a regular file is larger than 4 MiB; I/O when it cannot be inspected or read.
pub fn peek(path: &Path) -> Result<Entry, Error> {
    inspect_entry(path, false)
}

fn inspect_entry(path: &Path, refuse_shared: bool) -> Result<Entry, Error> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Entry::Missing),
        Err(source) => return Err(io_error("inspect", path, source)),
    };
    let kind = meta.file_type();
    if kind.is_symlink() {
        return Ok(Entry::Link);
    }
    if !kind.is_file() && !kind.is_dir() {
        return Ok(Entry::Other);
    }
    let mode = mode_of(&meta);
    if refuse_shared && mode & 0o022 != 0 {
        return Err(refused(path, "is writable by group or other users"));
    }
    if kind.is_dir() {
        return Ok(Entry::Dir);
    }
    let file = std::fs::File::open(path).map_err(|source| io_error("read", path, source))?;
    let mut bytes = Vec::new();
    file.take(READ_CAP + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| io_error("read", path, source))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > READ_CAP {
        return Err(refused(path, "is larger than 4 MiB"));
    }
    Ok(Entry::File { bytes, mode })
}

/// Read the regular file at `path` up to `cap` bytes, without checking group/other write bits.
/// Refuses a link or other non-regular entry seen at `lstat`, then opens by path without
/// rechecking file identity.
///
/// # Errors
/// Refused for a link or non-regular entry seen at `lstat`, or a file over `cap`; I/O when it
/// cannot be read.
pub fn read(path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    let (file, _) = open_regular(path)?;
    read_capped(path, &file, cap)
}

/// Read the regular file at `path` inside its Formation home directory, returning `Ok(None)`
/// when the home directory or the file does not exist yet.
///
/// Validates both the parent directory and the file against symbolic links, unexpected entry
/// types, foreign ownership (via `cw_fs`) and group/other write bits (`0o022`), while
/// allowing operator-owned readable modes such as `0755` and `0644`.
///
/// # Errors
/// Refused for a symlinked, non-directory, foreign-owned or group/other-writable parent
/// directory; for a symlinked, non-regular, foreign-owned, group/other-writable or oversized
/// file; or when the file changes while being opened or read. I/O when either cannot be
/// inspected or read.
pub fn read_owned(path: &Path, cap: u64) -> Result<Option<Vec<u8>>, Error> {
    if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty())
        && !classify_owned_dir(parent, cw_fs::inspect_dir(parent))?
    {
        return Ok(None);
    }
    match classify_owned_file(path, cw_fs::inspect_file(path))? {
        OwnedFile::Missing => Ok(None),
        OwnedFile::Private => read_private(path, cap).map(Some),
        OwnedFile::Readable => read_shared_mode_owned(path, cap).map(Some),
    }
}

pub(super) fn classify_owned_dir(dir: &Path, result: cw_fs::Result<bool>) -> Result<bool, Error> {
    match result {
        Ok(exists) => Ok(exists),
        Err(cw_fs::Error::Permissions { mode, .. }) if mode & 0o022 == 0 => Ok(true),
        Err(cw_fs::Error::Permissions { .. }) => {
            Err(refused(dir, "is writable by group or other users"))
        }
        Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotADirectory => {
            Err(refused(dir, "is not a directory"))
        }
        Err(other) => Err(fs_error(other)),
    }
}

pub(super) fn classify_owned_file(
    path: &Path,
    result: cw_fs::Result<bool>,
) -> Result<OwnedFile, Error> {
    match result {
        Ok(true) => Ok(OwnedFile::Private),
        Ok(false) => Ok(OwnedFile::Missing),
        Err(cw_fs::Error::Permissions { mode, .. }) if mode & 0o022 == 0 => Ok(OwnedFile::Readable),
        Err(cw_fs::Error::Permissions { .. }) => {
            Err(refused(path, "is writable by group or other users"))
        }
        Err(other) => Err(fs_error(other)),
    }
}

fn read_private(path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    match cw_fs::read(path, cw_fs::Cap::bytes(cap)) {
        Ok(bytes) => Ok(bytes),
        Err(cw_fs::Error::Permissions { mode, .. }) if mode & 0o022 == 0 => {
            read_shared_mode_owned(path, cap)
        }
        Err(cw_fs::Error::Permissions { .. }) => {
            Err(refused(path, "is writable by group or other users"))
        }
        Err(other) => Err(fs_error(other)),
    }
}

fn read_shared_mode_owned(path: &Path, cap: u64) -> Result<Vec<u8>, Error> {
    let before =
        std::fs::symlink_metadata(path).map_err(|source| io_error("inspect", path, source))?;
    if before.file_type().is_symlink() {
        return Err(fs_error(cw_fs::Error::Symlink {
            path: path.to_path_buf(),
        }));
    }
    if !before.is_file() {
        return Err(refused(path, "is not a regular file"));
    }
    if mode_of(&before) & 0o022 != 0 {
        return Err(refused(path, "is writable by group or other users"));
    }
    let file = File::open(path).map_err(|source| io_error("read", path, source))?;
    let opened = file
        .metadata()
        .map_err(|source| io_error("inspect", path, source))?;
    if !opened.is_file() {
        return Err(refused(path, "is not a regular file"));
    }
    if !same_file_version(&before, &opened) {
        return Err(refused(path, "changed while opening it"));
    }
    if mode_of(&opened) & 0o022 != 0 {
        return Err(refused(path, "is writable by group or other users"));
    }
    if matches!(
        classify_owned_file(path, cw_fs::inspect_file(path))?,
        OwnedFile::Missing
    ) {
        return Err(refused(path, "changed while reading it"));
    }
    let checked =
        std::fs::symlink_metadata(path).map_err(|source| io_error("inspect", path, source))?;
    if !same_file_version(&before, &checked) {
        return Err(refused(path, "changed while reading it"));
    }
    let mut bytes = Vec::new();
    (&file)
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|source| io_error("read", path, source))?;
    let after = file
        .metadata()
        .map_err(|source| io_error("inspect", path, source))?;
    if !same_file_version(&before, &after) {
        return Err(refused(path, "changed while reading it"));
    }
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > cap {
        return Err(fs_error(cw_fs::Error::TooLarge {
            path: path.to_path_buf(),
            cap,
        }));
    }
    Ok(bytes)
}

/// Read the executable without checking group/other write bits and retain the file version that
/// supplied the bytes. Refuses a link or other non-regular entry seen at `lstat`, and rechecks
/// file identity after opening and after reading.
///
/// # Errors
/// Refused if the destination changes during the read or file identity is unavailable on the
/// platform. Also returns the errors from [`read`].
pub fn read_for_replace(path: &Path, cap: u64) -> Result<(Vec<u8>, ReplacementTarget<'_>), Error> {
    if !cfg!(unix) {
        return Err(refused(
            path,
            "cannot be verified for replacement on this platform",
        ));
    }
    let (file, metadata) = open_regular(path)?;
    let opened = file
        .metadata()
        .map_err(|source| io_error("inspect", path, source))?;
    if !same_file_version(&metadata, &opened) {
        return Err(refused(path, "changed while opening it"));
    }
    let bytes = read_capped(path, &file, cap)?;
    let after = file
        .metadata()
        .map_err(|source| io_error("inspect", path, source))?;
    if !same_file_version(&metadata, &after) {
        return Err(refused(path, "changed while reading it"));
    }
    Ok((
        bytes,
        ReplacementTarget {
            path,
            metadata,
            _file: file,
        },
    ))
}

fn open_regular(path: &Path) -> Result<(File, Metadata), Error> {
    let metadata =
        std::fs::symlink_metadata(path).map_err(|source| io_error("inspect", path, source))?;
    if !metadata.is_file() {
        return Err(refused(path, "is not a regular file"));
    }
    let file = File::open(path).map_err(|source| io_error("read", path, source))?;
    Ok((file, metadata))
}

fn read_capped(path: &Path, file: &File, cap: u64) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|source| io_error("read", path, source))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > cap {
        return Err(refused(path, "is larger than expected"));
    }
    Ok(bytes)
}

/// Create an empty file at `path` (`0600`) that did not exist before, never following a link.
/// Returns `false`, creating nothing, when anything is already there.
///
/// # Errors
/// I/O when it cannot be created for another reason.
pub fn create_new(path: &Path) -> Result<bool, Error> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(_) => Ok(true),
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(source) => Err(io_error("create", path, source)),
    }
}

/// Durably create `path` (`0600`) holding `bytes` where nothing of that name exists, never
/// replacing anything, a link included. Returns `false`, writing nothing, when the name is taken:
/// a name already taken is never staged beside, and one taken during the write is not replaced.
///
/// # Errors
/// I/O when the path cannot be inspected, or the file cannot be staged, published or flushed.
pub fn create_file(path: &Path, bytes: &[u8]) -> Result<bool, Error> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => return Ok(false),
        Err(source) if source.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(io_error("inspect", path, source)),
    }
    match cw_fs::create_new(path, bytes) {
        Ok(()) => Ok(true),
        Err(cw_fs::Error::Io { source, .. }) if source.kind() == io::ErrorKind::AlreadyExists => {
            Ok(false)
        }
        Err(source) => Err(fs_error(source)),
    }
}

/// Whether `path` is a regular file with an execute bit, following links.
#[must_use]
pub fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && mode_of(&meta) & 0o111 != 0)
}

/// Inspect `dir` for an executable `program` (following links) without executing or reading bytes,
/// distinguishing a trusted candidate from a world-writable (`0o002`) directory or target.
#[must_use]
pub fn check_trusted_executable_in(dir: &Path, program: &str) -> TrustedExecutable {
    let Ok(dir_meta) = std::fs::metadata(dir) else {
        return TrustedExecutable::Absent;
    };
    if !dir_meta.is_dir() {
        return TrustedExecutable::Absent;
    }
    if mode_of(&dir_meta) & 0o002 != 0 {
        return TrustedExecutable::Untrusted;
    }
    let candidate = dir.join(program);
    let Ok(file_meta) = std::fs::metadata(&candidate) else {
        return TrustedExecutable::Absent;
    };
    if !file_meta.is_file() || mode_of(&file_meta) & 0o111 == 0 {
        return TrustedExecutable::Absent;
    }
    if mode_of(&file_meta) & 0o002 != 0 {
        return TrustedExecutable::Untrusted;
    }
    let Ok(resolved) = std::fs::canonicalize(&candidate) else {
        return TrustedExecutable::Untrusted;
    };
    let Some(parent) = resolved.parent() else {
        return TrustedExecutable::Untrusted;
    };
    let Ok(parent_meta) = std::fs::metadata(parent) else {
        return TrustedExecutable::Untrusted;
    };
    if !parent_meta.is_dir() || mode_of(&parent_meta) & 0o002 != 0 {
        return TrustedExecutable::Untrusted;
    }
    TrustedExecutable::Candidate(candidate)
}

/// Create `path` and its missing parents below `root` (`0700` each), refusing a link or a
/// non-directory on the way. `root` itself may be a link to a directory. Returns whether
/// anything was created.
///
/// # Errors
/// Refused when `root` (or its link target) or a component below it is writable by group or
/// other users, when `root` is not a directory, or when a component below it is a link or not a
/// directory; I/O when a link target cannot be resolved or a directory cannot be created.
pub fn ensure_dir(root: &Path, path: &Path) -> Result<bool, Error> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| refused(path, "is outside its provider directory"))?;
    let mut current = root.to_path_buf();
    let mut created = false;
    match inspect(root)? {
        Entry::Missing => {
            cw_fs::create_private_dir(root).map_err(fs_error)?;
            created = true;
        }
        Entry::Link => {
            let target =
                std::fs::metadata(root).map_err(|source| io_error("inspect", root, source))?;
            if !target.is_dir() {
                return Err(refused(root, "is not a directory"));
            }
            if mode_of(&target) & 0o022 != 0 {
                return Err(refused(root, "is writable by group or other users"));
            }
        }
        Entry::Dir => {}
        Entry::File { .. } | Entry::Other => return Err(refused(root, "is not a directory")),
    }
    for part in relative.components() {
        current.push(part);
        match inspect(&current)? {
            Entry::Dir => {}
            Entry::Missing => {
                cw_fs::create_private_dir(&current).map_err(fs_error)?;
                created = true;
            }
            Entry::Link => return Err(refused(&current, "is a symbolic link")),
            Entry::File { .. } | Entry::Other => {
                return Err(refused(&current, "is not a directory"));
            }
        }
    }
    Ok(created)
}

/// Replace `path` with `bytes` atomically via `cw_fs::write_atomic`, then set its permission bits
/// to `mode` (masked to `0o755` on Unix, via `std::fs::set_permissions`, which follows links).
///
/// # Errors
/// I/O when the write or the mode change fails.
pub fn write(path: &Path, bytes: &[u8], mode: u32) -> Result<(), Error> {
    cw_fs::write_atomic(path, bytes).map_err(fs_error)?;
    set_mode(path, mode)
}

/// Set the permission bits of `path` to `mode` (masked to `0o755` on Unix), following links via
/// `std::fs::set_permissions`.
///
/// # Errors
/// I/O when the mode cannot be set.
pub fn chmod(path: &Path, mode: u32) -> Result<(), Error> {
    set_mode(path, mode)
}

/// Durably replace the observed target with `from`, on the same filesystem. Lock the compare
/// and publication so two updates based on the same file cannot both commit. Returns `false`
/// when the destination is gone or has changed. The lock file stays beside the destination.
///
/// # Errors
/// Busy when another update holds the lock past the deadline. I/O or refusal when the lock,
/// inspection, flush or rename fails. A directory flush error occurs after publication, so
/// the replacement may already be visible even though this function returns an error.
pub fn durable_replace(from: &Path, target: &ReplacementTarget<'_>) -> Result<bool, Error> {
    durable_replace_with(from, target, |file| file.sync_all())
}

pub(super) fn durable_replace_with(
    from: &Path,
    target: &ReplacementTarget<'_>,
    sync: impl Fn(&File) -> io::Result<()>,
) -> Result<bool, Error> {
    let to = target.path;
    let name = to
        .file_name()
        .ok_or_else(|| refused(to, "has no file name"))?;
    let mut lock_name = OsString::from(".");
    lock_name.push(name);
    lock_name.push(".update.lock");
    let _lock = cw_fs::Lock::acquire(&to.with_file_name(lock_name), "formation update", LOCK_WAIT)
        .map_err(|source| Error::new(source.kind(), "update_lock", source))?;
    let current = match std::fs::symlink_metadata(to) {
        Ok(metadata) => metadata,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => return Err(io_error("inspect", to, source)),
    };
    if !current.is_file() || !same_file_version(&target.metadata, &current) {
        return Ok(false);
    }
    let staged = File::open(from).map_err(|source| io_error("open staged file", from, source))?;
    sync(&staged).map_err(|source| io_error("sync staged file", from, source))?;
    let parent = to
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = File::open(parent).map_err(|source| io_error("open directory", parent, source))?;
    std::fs::rename(from, to).map_err(|source| io_error("replace", to, source))?;
    dir.sync_all()
        .map_err(|source| io_error("sync directory after replacement", parent, source))?;
    Ok(true)
}

#[cfg(unix)]
fn same_file_version(left: &Metadata, right: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    left.dev() == right.dev()
        && left.ino() == right.ino()
        && left.len() == right.len()
        && left.mtime() == right.mtime()
        && left.mtime_nsec() == right.mtime_nsec()
        && left.ctime() == right.ctime()
        && left.ctime_nsec() == right.ctime_nsec()
}

#[cfg(not(unix))]
fn same_file_version(_: &Metadata, _: &Metadata) -> bool {
    false
}

/// The absolute path of `path` with every link resolved.
///
/// # Errors
/// I/O when a component is missing or cannot be read.
pub fn canonical(path: &Path) -> Result<PathBuf, Error> {
    std::fs::canonicalize(path).map_err(|source| io_error("resolve", path, source))
}

/// Resolve an absolute provider configuration root to a stable physical path.
///
/// Every `..` requires an existing traversable directory before ascending, matching OS traversal
/// instead of accepting regular files or missing directories. A non-leading `.` segment likewise
/// requires the preceding component to be an existing real directory: `Path::components()` strips
/// such segments, so they are read from the raw path and checked with `lstat`
/// (`symlink_metadata`) without following links, refusing a missing component, a regular file or
/// a symlink there (so a trailing `.` never dereferences the final component). Existing ancestors
/// above the final component are canonicalized and only missing directory names plus the final
/// component are appended, preserving final-link refusal on the configured root itself.
///
/// # Errors
/// Refused when traversal ascends through a missing path, non-directory, broken link or
/// non-traversable directory, when a `.` segment follows anything but an existing directory, or
/// when an existing ancestor is not a traversable directory; I/O when the filesystem cannot be
/// inspected.
pub fn resolve_root(path: &Path) -> Result<PathBuf, Error> {
    let current = normalize_traversals(path)?;
    let Some(leaf) = current.file_name().map(OsString::from) else {
        return Ok(current);
    };
    let Some(parent) = current
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Ok(current);
    };
    let mut resolved = resolve_existing_ancestors(parent)?;
    push_normal_component(&mut resolved, &leaf);
    Ok(resolved)
}

/// Resolve an absolute base directory (such as `HOME`) to a stable physical path, resolving a
/// symlink at the directory itself while validating traversals and appending any missing suffix.
/// A non-leading `.` segment requires the preceding component to be an existing real directory
/// (checked by `lstat` on the raw segment; see [`resolve_root`]), refusing a missing component, a
/// regular file or a symlink there even though a symlink at the directory itself resolves.
///
/// # Errors
/// Refused when traversal ascends through a missing path, non-directory, broken link or
/// non-traversable directory, when a `.` segment follows anything but an existing directory, or
/// when an existing ancestor is not a traversable directory; I/O when the filesystem cannot be
/// inspected.
pub fn resolve_dir(path: &Path) -> Result<PathBuf, Error> {
    let current = normalize_traversals(path)?;
    resolve_existing_ancestors(&current)
}

fn normalize_traversals(path: &Path) -> Result<PathBuf, Error> {
    // `components()` strips every non-leading `.` on non-verbatim paths and yields `CurDir` for
    // every `.` on verbatim paths, so align the raw segments after any prefix/root with the
    // remaining components and check each raw `.` against the path built so far.
    let root = leading_raw_root(path.components().map(LeadingComponent::from_component));
    let bytes = path.as_os_str().as_encoded_bytes();
    let mut raw = raw_segments(bytes, root, cfg!(windows)).peekable();
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => current.push(prefix.as_os_str()),
            Component::RootDir => current.push(Component::RootDir.as_os_str()),
            Component::CurDir => check_cur_dirs(&mut raw, &current)?,
            Component::ParentDir => {
                check_cur_dirs(&mut raw, &current)?;
                raw.next();
                current = traversable_dir(&current)?;
                current.pop();
            }
            Component::Normal(part) => {
                check_cur_dirs(&mut raw, &current)?;
                raw.next();
                push_normal_component(&mut current, part);
            }
        }
    }
    check_cur_dirs(&mut raw, &current)?;
    Ok(current)
}

/// Extract the leading prefix/root metadata without consuming any `CurDir` segment.
///
/// Windows verbatim paths yield `Component::CurDir` for every `.` segment (including directly
/// after the root), so stopping before `CurDir` keeps those segments in `raw_segments`.
pub(super) fn leading_raw_root(components: impl IntoIterator<Item = LeadingComponent>) -> RawRoot {
    let mut root = RawRoot {
        prefix_len: 0,
        has_root: false,
        verbatim: false,
    };
    for component in components {
        match component {
            LeadingComponent::Prefix { len, verbatim } => {
                root.prefix_len = len;
                root.verbatim = verbatim;
            }
            LeadingComponent::RootDir => {
                root.has_root = true;
                break;
            }
            LeadingComponent::CurDir | LeadingComponent::ParentDir | LeadingComponent::Normal => {
                break;
            }
        }
    }
    root
}

/// Raw path segments following `root`, split only on the active body separators without advancing
/// past the end of `bytes` when `Component::RootDir` is synthesized for an implicit-root prefix.
///
/// Rust's `Path::components()` checks the single physical root byte after a prefix with
/// `has_physical_root` (accepting `/` or `\` on Windows even for verbatim prefixes such as
/// `\\?\C:/...`), while body components on a verbatim path split only on `\`.
pub(super) fn raw_segments(
    bytes: &[u8],
    root: RawRoot,
    windows: bool,
) -> impl Iterator<Item = &[u8]> {
    let mut tail = bytes.get(root.prefix_len..).unwrap_or(b"");
    if root.has_root
        && let Some(&first) = tail.first()
        && is_root_separator(first, windows)
    {
        tail = &tail[1..];
    }
    tail.split(move |byte| is_separator(*byte, root.verbatim, windows))
        .filter(|segment| !segment.is_empty())
}

/// Append a single `Component::Normal` without letting `PathBuf::push` reparse `part`.
///
/// On Windows, `PathBuf::push` parses `part` as an independent non-verbatim path (normalizing `/`
/// into `\`, resolving `..`, or truncating/clearing `buf` on leading `/` or drive prefixes such as
/// `C:foo`). Appending raw encoded bytes with a single separator when needed preserves the exact
/// component on both verbatim and non-verbatim paths.
pub(super) fn push_normal_component_with(
    buf: &mut PathBuf,
    part: &OsStr,
    verbatim: bool,
    windows: bool,
) {
    let bytes = buf.as_os_str().as_encoded_bytes();
    if let Some(&last) = bytes.last() {
        let at_bare_drive = windows && is_bare_drive_prefix(bytes);
        if !at_bare_drive && !is_separator(last, verbatim, windows) {
            let sep = if windows { "\\" } else { "/" };
            buf.as_mut_os_string().push(sep);
        }
    }
    buf.as_mut_os_string().push(part);
}

fn push_normal_component(buf: &mut PathBuf, part: &OsStr) {
    push_normal_component_with(buf, part, is_verbatim_path(buf), cfg!(windows));
}

fn is_verbatim_path(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if prefix.kind().is_verbatim()
    )
}

fn is_bare_drive_prefix(bytes: &[u8]) -> bool {
    matches!(bytes, [drive, b':'] if drive.is_ascii_alphabetic())
}

fn check_cur_dirs<'a>(
    raw: &mut std::iter::Peekable<impl Iterator<Item = &'a [u8]>>,
    current: &Path,
) -> Result<(), Error> {
    while matches!(raw.peek(), Some(segment) if *segment == b".") {
        raw.next();
        require_real_dir(current)?;
    }
    Ok(())
}

fn require_real_dir(current: &Path) -> Result<(), Error> {
    if current.as_os_str().is_empty() {
        return Ok(());
    }
    match std::fs::symlink_metadata(current) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(meta) if meta.file_type().is_symlink() => Err(refused(current, "is a symbolic link")),
        Ok(_) => Err(refused(current, "is not a directory")),
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            Err(refused(current, "does not exist"))
        }
        Err(source) if source.kind() == io::ErrorKind::NotADirectory => {
            Err(refused(current, "is not a directory"))
        }
        Err(source) if source.kind() == io::ErrorKind::PermissionDenied => {
            Err(refused(current, "is not a traversable directory"))
        }
        Err(source) => Err(io_error("inspect", current, source)),
    }
}

fn is_root_separator(byte: u8, windows: bool) -> bool {
    is_separator(byte, false, windows)
}

fn is_separator(byte: u8, verbatim: bool, windows: bool) -> bool {
    if verbatim {
        windows && byte == b'\\'
    } else {
        byte == b'/' || (windows && byte == b'\\')
    }
}

fn resolve_existing_ancestors(dir: &Path) -> Result<PathBuf, Error> {
    let mut missing = Vec::new();
    let mut cursor = dir;
    loop {
        match std::fs::symlink_metadata(cursor) {
            Ok(_) => {
                let mut resolved = traversable_dir(cursor)?;
                for part in missing.into_iter().rev() {
                    push_normal_component(&mut resolved, part);
                }
                return Ok(resolved);
            }
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                let Some(name) = cursor.file_name() else {
                    return Err(io_error("resolve", cursor, source));
                };
                missing.push(name);
                let Some(parent) = cursor.parent() else {
                    return Err(io_error("resolve", cursor, source));
                };
                cursor = parent;
            }
            Err(source) if source.kind() == io::ErrorKind::NotADirectory => {
                return Err(refused(cursor, "has a non-directory ancestor"));
            }
            Err(source) => return Err(io_error("inspect", cursor, source)),
        }
    }
}

fn traversable_dir(path: &Path) -> Result<PathBuf, Error> {
    match std::fs::metadata(path.join(".")) {
        Ok(meta) if meta.is_dir() => canonical(path),
        Ok(_) => Err(refused(path, "is not a directory")),
        Err(source) if source.kind() == io::ErrorKind::NotADirectory => {
            Err(refused(path, "is not a directory"))
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            Err(refused(path, "does not exist"))
        }
        Err(source) if source.kind() == io::ErrorKind::PermissionDenied => {
            Err(refused(path, "is not a traversable directory"))
        }
        Err(source) => Err(io_error("inspect", path, source)),
    }
}

/// Byte size of an existing private regular file via `lstat` alone, returning `Ok(None)` when
/// absent. Never opens a file descriptor (so SQLite POSIX locks in this process stay intact) and
/// refuses symlinks, non-regular entries, foreign owners and group/other permission bits.
pub(crate) fn file_len(path: &Path) -> Result<Option<u64>, Error> {
    if !cw_fs::inspect_file(path).map_err(Failure::from)? {
        return Ok(None);
    }
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(Failure::from(cw_fs::Error::Io {
                action: "inspect",
                path: path.to_path_buf(),
                source,
            })
            .into());
        }
    };
    if meta.file_type().is_symlink() {
        return Err(Failure::from(cw_fs::Error::Symlink {
            path: path.to_path_buf(),
        })
        .into());
    }
    if !meta.is_file() {
        return Err(Failure::from(cw_fs::Error::Io {
            action: "inspect",
            path: path.to_path_buf(),
            source: io::Error::other("expected a regular file"),
        })
        .into());
    }
    Ok(Some(meta.len()))
}

/// Remove the regular file at `path`; a missing file satisfies the call.
///
/// # Errors
/// I/O when it cannot be removed.
pub fn remove(path: &Path) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(io_error("remove", path, source)),
    }
}

/// Whether `path` is, or holds at any depth, anything but a directory. A missing path is empty.
pub(crate) fn holds_files(path: &Path) -> Result<bool, Error> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => return Err(io_error("inspect", path, source)),
    };
    if !meta.is_dir() {
        return Ok(true);
    }
    for entry in std::fs::read_dir(path).map_err(|source| io_error("list", path, source))? {
        let entry = entry.map_err(|source| io_error("list", path, source))?;
        if holds_files(&entry.path())? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Remove the directory at `path` when it is empty; otherwise leave it.
///
/// # Errors
/// I/O when an empty directory cannot be removed.
pub fn remove_empty_dir(path: &Path) -> Result<(), Error> {
    let empty = match std::fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_none(),
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => return Err(io_error("list", path, source)),
    };
    if !empty {
        return Ok(());
    }
    std::fs::remove_dir(path).map_err(|source| io_error("remove directory", path, source))
}

/// Take the `formation init` lock at `path`, a file in the private Formation home.
///
/// # Errors
/// Busy when another run holds it past ten seconds; the `cw_fs` lock errors otherwise.
pub fn lock(path: &Path) -> Result<ScaffoldLock, Error> {
    cw_fs::Lock::acquire(path, "formation init", LOCK_WAIT)
        .map(|lock| ScaffoldLock { _lock: lock })
        .map_err(fs_error)
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777
}

#[cfg(not(unix))]
fn mode_of(_: &std::fs::Metadata) -> u32 {
    0o600
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), Error> {
    let permissions = std::os::unix::fs::PermissionsExt::from_mode(mode & 0o755);
    std::fs::set_permissions(path, permissions).map_err(|source| io_error("set mode", path, source))
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) -> Result<(), Error> {
    Ok(())
}

fn fs_error(source: cw_fs::Error) -> Error {
    Failure::Scaffold(source).into()
}

fn io_error(action: &'static str, path: &Path, source: io::Error) -> Error {
    fs_error(cw_fs::Error::Io {
        action,
        path: path.to_path_buf(),
        source,
    })
}

fn refused(path: &Path, why: &'static str) -> Error {
    Failure::ScaffoldRefused(path.to_path_buf(), why).into()
}

/// Resolve the verifier and external owner from a root-controlled system directory, or `None`
/// when the host has none installed.
///
/// Only a missing directory under protected parents counts as not installed. Anything else that
/// is missing, unreadable or unprotected is an error, so a broken verifier is never skipped.
#[cfg(unix)]
pub fn close_fence_config() -> Result<Option<(std::path::PathBuf, String)>, Error> {
    // /etc is a documented system alias on macOS. Resolve that alias alone, then
    // inspect the untrusted suffix's components without following any other link.
    let system = canonical(Path::new("/etc"))?;
    let directory = system.join("formation").join("close-fence");
    load_close_fence_config(&directory, Path::new("/"), 0)
}

/// Refuse verification when file ownership guarantees are unavailable.
#[cfg(not(unix))]
pub fn close_fence_config() -> Result<Option<(std::path::PathBuf, String)>, Error> {
    Err(refused(
        Path::new("/etc/formation/close-fence"),
        "host verifier ownership is unavailable on this platform",
    ))
}

/// Load the verifier in `directory`, trusting only entries that `owner` alone can write, from
/// `anchor` down. Production passes `/` and root; tests pass a directory they control.
#[cfg(unix)]
pub(super) fn load_close_fence_config(
    directory: &Path,
    anchor: &Path,
    owner: u32,
) -> Result<Option<(std::path::PathBuf, String)>, Error> {
    use std::os::unix::fs::MetadataExt;
    // Only the anchor's own parents are skipped, so an unrelated anchor skips nothing.
    let trusted = directory
        .ancestors()
        .filter(|path| *path == anchor || !anchor.starts_with(path));
    for path in trusted.collect::<Vec<_>>().into_iter().rev() {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(io_error("inspect", path, source)),
        };
        if !meta.is_dir() || meta.uid() != owner || mode_of(&meta) & 0o022 != 0 {
            return Err(refused(path, "is not a protected system directory"));
        }
    }
    let path = directory.join("formation-close-fence");
    let owner_file = directory.join("owner");
    for file in [&path, &owner_file] {
        let meta =
            std::fs::symlink_metadata(file).map_err(|source| io_error("inspect", file, source))?;
        if !meta.is_file() || meta.uid() != owner || mode_of(&meta) & 0o022 != 0 {
            return Err(refused(
                file,
                "must be a protected file owned by the host administrator",
            ));
        }
    }
    if !is_executable(&path) {
        return Err(refused(&path, "is not executable"));
    }
    let bytes = read(&owner_file, 128)?;
    let external = std::str::from_utf8(&bytes)
        .map_err(|_| refused(&owner_file, "is not UTF-8"))?
        .trim();
    if !crate::contract::bounded_identifier(external) {
        return Err(refused(&owner_file, "does not name a valid owner"));
    }
    Ok(Some((path, external.to_owned())))
}
