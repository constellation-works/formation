//! Verify the external owner's independently observed admission fence.

use cw_base::Error;
use formation_store::contract::bounded_identifier;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

use super::refusal;

/// Port for a host-qualified external admission observation.
pub trait FencePort {
    /// Whether the host has a verifier installed. One that is installed but cannot be trusted
    /// is an error, never `false`.
    fn installed(&self) -> Result<bool, Error>;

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
    fn verify(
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

/// The closer's own word that no outside writer still works for the group.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Confirmation {
    revision: u64,
    no_outside_writers: bool,
}

impl Confirmation {
    pub(super) fn covers(&self, revision: u64) -> bool {
        self.no_outside_writers && self.revision == revision
    }
}

/// What stands behind the claim that no outside writer can still act on the group.
pub(super) enum Quiet {
    /// The installed verifier observed a lease that holds until this Unix time.
    Observed(i64),
    /// No verifier is installed; the closer confirmed it.
    Stated,
}

impl Quiet {
    pub(super) fn expired(&self, now: i64) -> bool {
        matches!(self, Self::Observed(until) if now >= *until)
    }
}

/// Judge the inventory's fence or confirmation. An installed verifier always decides.
pub(super) fn quiet(
    fence: Option<&Fence>,
    confirmation: Option<&Confirmation>,
    host: &dyn FencePort,
    group: &str,
    revision: u64,
    now: i64,
) -> Result<Quiet, Error> {
    if host.installed()? {
        return fence
            .ok_or_else(|| {
                refusal(
                    "this host has a close fence checker; name its `admission_fence` in the \
                     inventory",
                )
            })?
            .verify(host, group, revision, now)
            .map(Quiet::Observed);
    }
    if confirmation.is_some_and(|confirmation| confirmation.covers(revision)) {
        return Ok(Quiet::Stated);
    }
    Err(refusal(&format!(
        "this host has no close fence checker, so the closer must confirm that no drain or other \
         outside writer still works for this group: check, add \"closer_confirmation\": \
         {{\"revision\": {revision}, \"no_outside_writers\": true}} to the inventory and save \
         it again"
    )))
}

/// Load the host's root-owned verifier and owner declaration, or `None` when none is installed.
/// No caller path is accepted.
pub fn host_close_fence() -> Result<Option<(PathBuf, String)>, Error> {
    formation_store::scaffold::close_fence_config().map_err(|_| {
        refusal(
            "the host's close fence checker is incomplete or not protected; \
             ask its administrator to repair or remove it",
        )
    })
}
