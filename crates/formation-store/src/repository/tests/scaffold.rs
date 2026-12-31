use cw_base::Kind;
use std::io;
use std::path::{Path, PathBuf};

use crate::repository::scaffold::{
    OwnedFile, classify_owned_dir, classify_owned_file, durable_replace_with, read,
    read_for_replace, read_owned, write,
};
#[cfg(unix)]
use crate::repository::scaffold::{canonical, load_close_fence_config, resolve_dir, resolve_root};

#[test]
fn staged_flush_failure_preserves_the_original_and_reports_the_error()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let target = root.path().join("formation");
    let staged = root.path().join("staged");
    write(&target, b"original", 0o600)?;
    write(&staged, b"replacement", 0o600)?;
    let (_, observed) = read_for_replace(&target, 1024)?;

    let result = durable_replace_with(&staged, &observed, |_| {
        Err(io::Error::other("injected flush failure"))
    });

    assert!(
        result.as_ref().is_err_and(|error| {
            format!("{error:?}").contains("injected flush failure")
                && format!("{error:?}").contains("sync staged file")
        }),
        "{result:?}"
    );
    assert_eq!(read(&target, 1024)?, b"original");
    assert_eq!(read(&staged, 1024)?, b"replacement");
    Ok(())
}

#[test]
fn classify_owned_dir_maps_owner_type_and_mode_outcomes() {
    let dir = Path::new("/home/op/.formation");
    assert_eq!(classify_owned_dir(dir, Ok(false)).ok(), Some(false));
    assert_eq!(classify_owned_dir(dir, Ok(true)).ok(), Some(true));
    assert_eq!(
        classify_owned_dir(
            dir,
            Err(cw_fs::Error::Permissions {
                path: dir.to_path_buf(),
                mode: 0o755,
                fix: "700",
            })
        )
        .ok(),
        Some(true)
    );

    let refused = [
        (
            "group and other writable",
            cw_fs::Error::Permissions {
                path: dir.to_path_buf(),
                mode: 0o777,
                fix: "700",
            },
            "writable by group or other users",
        ),
        (
            "group writable",
            cw_fs::Error::Permissions {
                path: dir.to_path_buf(),
                mode: 0o720,
                fix: "700",
            },
            "writable by group or other users",
        ),
        (
            "other writable",
            cw_fs::Error::Permissions {
                path: dir.to_path_buf(),
                mode: 0o702,
                fix: "700",
            },
            "writable by group or other users",
        ),
        (
            "symlink",
            cw_fs::Error::Symlink {
                path: dir.to_path_buf(),
            },
            "symbolic link",
        ),
        (
            "foreign owner",
            cw_fs::Error::ForeignOwner {
                path: dir.to_path_buf(),
                owner: 12345,
                uid: 1000,
            },
            "owned by uid 12345",
        ),
        (
            "non-directory",
            cw_fs::Error::Io {
                action: "inspect",
                path: dir.to_path_buf(),
                source: io::Error::new(io::ErrorKind::NotADirectory, "expected a directory"),
            },
            "not a directory",
        ),
    ];
    for (name, input, fragment) in refused {
        let error = classify_owned_dir(dir, Err(input)).err();
        assert!(
            error.as_ref().is_some_and(|err| {
                err.kind() == Kind::Refused && err.to_string().contains(fragment)
            }),
            "{name}: {error:?}"
        );
    }
}

#[test]
fn classify_owned_file_maps_owner_type_and_mode_outcomes() {
    let path = PathBuf::from("/home/op/.formation/duty.toml");
    assert_eq!(
        classify_owned_file(&path, Ok(false)).ok(),
        Some(OwnedFile::Missing)
    );
    assert_eq!(
        classify_owned_file(&path, Ok(true)).ok(),
        Some(OwnedFile::Private)
    );
    for mode in [0o644, 0o640] {
        assert_eq!(
            classify_owned_file(
                &path,
                Err(cw_fs::Error::Permissions {
                    path: path.clone(),
                    mode,
                    fix: "600",
                })
            )
            .ok(),
            Some(OwnedFile::Readable),
            "mode {mode:o}"
        );
    }

    let refused = [
        (
            "group and other writable",
            cw_fs::Error::Permissions {
                path: path.clone(),
                mode: 0o622,
                fix: "600",
            },
            "writable by group or other users",
        ),
        (
            "group writable",
            cw_fs::Error::Permissions {
                path: path.clone(),
                mode: 0o664,
                fix: "600",
            },
            "writable by group or other users",
        ),
        (
            "symlink",
            cw_fs::Error::Symlink { path: path.clone() },
            "symbolic link",
        ),
        (
            "directory",
            cw_fs::Error::NotRegular {
                path: path.clone(),
                found: cw_fs::EntryKind::Directory,
            },
            "not a regular file",
        ),
        (
            "foreign owner",
            cw_fs::Error::ForeignOwner {
                path: path.clone(),
                owner: 12345,
                uid: 1000,
            },
            "owned by uid 12345",
        ),
    ];
    for (name, input, fragment) in refused {
        let error = classify_owned_file(&path, Err(input)).err();
        assert!(
            error.as_ref().is_some_and(|err| {
                err.kind() == Kind::Refused && err.to_string().contains(fragment)
            }),
            "{name}: {error:?}"
        );
    }
}

#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "unit test creates fixture directories, symlinks and modes"
)]
#[test]
fn read_owned_enforces_home_and_file_modes_and_caps() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let set_mode = |path: &Path, mode: u32| -> io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let missing_home = root.path().join("missing-home");
    assert_eq!(read_owned(&missing_home.join("duty.toml"), 64)?, None);

    let home = root.path().join("formation-home");
    std::fs::create_dir(&home)?;
    set_mode(&home, 0o700)?;
    let duty = home.join("duty.toml");
    assert_eq!(read_owned(&duty, 64)?, None);

    write(&duty, b"private", 0o600)?;
    assert_eq!(
        read_owned(&duty, 64)?.as_deref(),
        Some(b"private".as_slice())
    );

    set_mode(&home, 0o755)?;
    set_mode(&duty, 0o644)?;
    assert_eq!(
        read_owned(&duty, 64)?.as_deref(),
        Some(b"private".as_slice())
    );

    let too_large = read_owned(&duty, 4);
    assert!(
        too_large.as_ref().is_err_and(|err| {
            err.kind() == Kind::Refused && err.to_string().contains("larger than 4 bytes")
        }),
        "{too_large:?}"
    );

    set_mode(&home, 0o777)?;
    let writable_home = read_owned(&duty, 64);
    assert!(
        writable_home.as_ref().is_err_and(|err| {
            err.kind() == Kind::Refused
                && err.to_string().contains("writable by group or other users")
        }),
        "{writable_home:?}"
    );
    Ok(())
}

/// The public path is under `/etc`, which a test cannot prepare, so the loader is judged here,
/// with a temporary directory standing in for `/` and its owner for root.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "unit test creates and removes fixture verifier files and modes"
)]
#[test]
fn a_close_fence_checker_counts_as_absent_only_under_protected_parents()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    // Fixture modes are set outright, so they do not follow the umask.
    let set_mode = |path: &Path, mode: u32| -> io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    };

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let anchor = canonical(root.path())?;
    let uid = std::fs::metadata(&anchor)?.uid();
    let parent = anchor.join("formation");
    let directory = parent.join("close-fence");
    let checker = directory.join("formation-close-fence");
    let owner = directory.join("owner");
    let load = || load_close_fence_config(&directory, &anchor, uid);
    assert_eq!(load()?, None);

    // A directory that exists but holds no verifier is broken, not absent.
    std::fs::create_dir_all(&directory)?;
    set_mode(&parent, 0o755)?;
    set_mode(&directory, 0o755)?;
    assert!(load().is_err());

    write(&checker, b"#!/bin/sh\n", 0o755)?;
    write(&owner, b"external-owner\n", 0o644)?;
    set_mode(&checker, 0o755)?;
    set_mode(&owner, 0o644)?;
    assert_eq!(
        load()?,
        Some((checker.clone(), "external-owner".to_owned()))
    );
    assert!(load_close_fence_config(&directory, &anchor, uid.wrapping_add(1)).is_err());
    // The production trust root does not accept the same files.
    assert!(load_close_fence_config(&directory, Path::new("/"), 0).is_err());

    for (path, broken, sound) in [
        (&checker, 0o644, 0o755),
        (&checker, 0o775, 0o755),
        (&owner, 0o664, 0o644),
    ] {
        set_mode(path, broken)?;
        assert!(load().is_err(), "{path:?} {broken:o}");
        set_mode(path, sound)?;
    }
    std::fs::remove_file(&owner)?;
    assert!(load().is_err());

    // Nothing is taken as absent below a directory another user could have emptied.
    std::fs::remove_file(&checker)?;
    std::fs::remove_dir(&directory)?;
    assert_eq!(load()?, None);
    set_mode(&parent, 0o775)?;
    assert!(load().is_err());
    Ok(())
}

#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "unit test creates fixture directories, symlinks and modes"
)]
#[test]
fn resolve_root_and_dir_refuse_dot_after_missing_file_or_link()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let base = root.path();
    let phys = canonical(base)?;
    let existing = base.join("existing");
    std::fs::create_dir(&existing)?;
    std::fs::write(base.join("ordinary-file"), b"keep")?;
    let target = base.join("claude-target");
    std::fs::create_dir(&target)?;
    let link = base.join("claude-link");
    std::os::unix::fs::symlink(&target, &link)?;

    let refused_cases = [
        (
            base.join("missing").join(".").join("claude"),
            "does not exist",
        ),
        (base.join("missing").join("."), "does not exist"),
        (base.join("ordinary-file").join("."), "is not a directory"),
        (base.join("claude-link").join("."), "is a symbolic link"),
    ];
    for (path, fragment) in &refused_cases {
        for (name, result) in [
            ("resolve_root", resolve_root(path)),
            ("resolve_dir", resolve_dir(path)),
        ] {
            assert!(
                result.as_ref().is_err_and(|err| {
                    err.kind() == Kind::Refused && err.to_string().contains(fragment)
                }),
                "{name} {path:?}: {result:?} (want {fragment})"
            );
        }
    }

    // A `.` after an existing directory and a missing suffix still resolve.
    assert_eq!(
        resolve_root(&existing.join(".").join("claude"))?,
        phys.join("existing").join("claude")
    );
    assert_eq!(resolve_root(&existing.join("."))?, phys.join("existing"));
    assert_eq!(
        resolve_dir(&existing.join(".").join("home"))?,
        phys.join("existing").join("home")
    );
    assert_eq!(resolve_dir(&existing.join("."))?, phys.join("existing"));
    // Without `.`, a missing suffix and a final link keep their previous meaning.
    assert_eq!(
        resolve_root(&base.join("missing").join("claude"))?,
        phys.join("missing").join("claude")
    );
    assert_eq!(resolve_root(&link)?, phys.join("claude-link"));
    assert_eq!(resolve_dir(&link)?, phys.join("claude-target"));
    Ok(())
}
