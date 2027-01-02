//! The installation receipt (`<Formation home>/init.json`): what `formation init` owns.
//!
//! A file is owned while its digest matches the one recorded when `init` wrote it; a hook group
//! while it is present exactly as recorded. Anything else is the user's and is preserved.

use cw_base::{Error, Kind};
use formation_store::scaffold::{self, Entry};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The receipt format this binary writes and reads.
const FORMAT: u32 = 1;

/// Recovery state for a hook file preserved unmerged by an earlier `init`.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SkippedHook {
    /// Events that failed to merge and remain eligible for automatic recovery (empty when only
    /// whole-file unreadable/unmergeable skips occurred).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) events: Vec<String>,
    /// Events already observed as intentionally removed or edited while the file was skipped;
    /// recovery must never silently re-register them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) opted_out: Vec<String>,
}

/// What one provider's install owns.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Owned {
    /// Absolute path of each owned file and the digest of the bytes written.
    #[serde(default)]
    pub(super) files: BTreeMap<String, String>,
    /// Absolute path of each merged hook file, then each event and the groups added there.
    #[serde(default)]
    pub(super) hooks: BTreeMap<String, BTreeMap<String, Vec<Value>>>,
    /// Hook files whose previous `init` run preserved an unmergeable file, mapped to their
    /// pending recovery state.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) skipped_hooks: BTreeMap<String, SkippedHook>,
}

/// The receipt.
#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    format: u32,
    /// The version of the executable that last ran `init`.
    pub(super) version: String,
    /// Each provider's owned files and hooks, keyed by provider name.
    #[serde(default)]
    pub(super) providers: BTreeMap<String, Owned>,
}

impl Receipt {
    /// Read the receipt at `path`, or start an empty one. Returns it and its bytes.
    pub(super) fn load(path: &Path) -> Result<(Self, Option<Vec<u8>>), Error> {
        match scaffold::inspect(path)? {
            Entry::Missing => Ok((
                Self {
                    format: FORMAT,
                    version: String::new(),
                    providers: BTreeMap::new(),
                },
                None,
            )),
            Entry::File { bytes, .. } => Ok((Self::decode(path, &bytes)?, Some(bytes))),
            Entry::Dir | Entry::Link | Entry::Other => Err(invalid(path)),
        }
    }

    /// Only an operator-owned receipt can authorize removal of client integrations.
    pub(super) fn load_owned(path: &Path) -> Result<Option<Self>, Error> {
        scaffold::read_owned(path, 4 * 1024 * 1024)?
            .map(|bytes| Self::decode(path, &bytes))
            .transpose()
    }

    fn decode(path: &Path, bytes: &[u8]) -> Result<Self, Error> {
        let receipt: Self = serde_json::from_slice(bytes).map_err(|_| invalid(path))?;
        if receipt.format != FORMAT {
            return Err(invalid(path));
        }
        Ok(receipt)
    }

    /// The receipt as pretty JSON with a trailing newline.
    pub(super) fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut bytes = serde_json::to_vec_pretty(self)
            .map_err(|source| Error::new(Kind::Internal, "init_receipt", source))?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// A stable 64-bit FNV-1a digest of `bytes`, as `fnv1a64:<hex>`. It detects edits to files
/// `init` wrote; it is not a security check.
pub(super) fn digest(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}")
}

fn invalid(path: &Path) -> Error {
    Error::new(
        Kind::Config,
        "init_receipt",
        std::io::Error::other(format!(
            "invalid formation init receipt {}. Restore a valid backup before retrying",
            path.display()
        )),
    )
}
