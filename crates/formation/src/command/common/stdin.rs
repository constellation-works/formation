//! Bounded standard-input reads for commands that take a JSON document.

use std::io::{self, Read};

pub(crate) enum ReadError {
    Io(io::Error),
    TooLarge,
}

impl ReadError {
    pub(crate) fn into_io(self, max: u64, label: &str) -> io::Error {
        match self {
            Self::Io(error) => error,
            Self::TooLarge => io::Error::other(format!("{label} exceeds {} KiB", max / 1024)),
        }
    }
}

/// Read all of standard input, refusing a document larger than `max` bytes.
pub(crate) fn read_bounded(max: u64) -> Result<Vec<u8>, ReadError> {
    read_from(io::stdin().lock(), max)
}

pub(super) fn read_from(reader: impl Read, max: u64) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    reader
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(ReadError::Io)?;
    if bytes.len() as u64 > max {
        return Err(ReadError::TooLarge);
    }
    Ok(bytes)
}
