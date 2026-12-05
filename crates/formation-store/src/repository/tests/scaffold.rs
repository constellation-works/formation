use std::io;

use crate::repository::scaffold::{durable_replace_with, read, read_for_replace, write};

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
