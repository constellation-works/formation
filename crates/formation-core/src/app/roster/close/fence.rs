//! Verify the external owner's independently observed admission fence.

use cw_base::Error;
use formation_store::contract::bounded_identifier;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

use super::refusal;

/// Port for a host-qualified external admission observation.
pub trait FencePort {
    /// Return the host-configured owner and the externally observed lease.
    fn observe(&self, args: &[String], timeout: Duration) -> Result<(String, Vec<u8>), Error>;
}

/// Fence identity, as named in the closing inventory.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fence {
    id: String,
    owner: String,
}

impl Fence {
    pub(super) fn verify(
        &self,
        host: &dyn FencePort,
        group: &str,
        revision: u64,
        now: i64,
    ) -> Result<i64, Error> {
        if !bounded_identifier(&self.id) || !bounded_identifier(&self.owner) {
            return Err(refusal(
                "inventory must name the external fence ID and owner",
            ));
        }
        let args = [
            "status".to_owned(),
            "--group".to_owned(),
            group.to_owned(),
            "--revision".to_owned(),
            revision.to_string(),
            "--fence".to_owned(),
            self.id.clone(),
        ];
        let (owner, bytes) = host.observe(&args, Duration::from_secs(5))?;
        if owner != self.owner {
            return Err(refusal(
                "inventory fence owner differs from the host configuration",
            ));
        }
        let observed: Observed = serde_json::from_slice(&bytes)
            .map_err(|_| refusal("the external fence adapter returned invalid evidence"))?;
        if observed.id != self.id
            || observed.owner != owner
            || observed.group != group
            || observed.revision != revision
            || !observed.active
            || observed.valid_until <= now
            || !observed.active_writers.is_empty()
        {
            return Err(refusal(
                "the external fence is inactive, stale, or still has writers",
            ));
        }
        Ok(observed.valid_until)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observed {
    id: String,
    owner: String,
    group: String,
    revision: u64,
    valid_until: i64,
    active: bool,
    active_writers: Vec<String>,
}

/// Load the host's root-owned verifier and owner declaration. No caller path is accepted.
pub fn host_close_fence() -> Result<(PathBuf, String), Error> {
    formation_store::scaffold::close_fence_config()
        .map_err(|_| refusal("the host has no trusted close fence configuration"))
}
