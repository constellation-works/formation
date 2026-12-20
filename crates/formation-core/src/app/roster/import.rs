//! Authorize a manual historical import before entering the store.

use cw_base::{Error, Kind};
use formation_store::HomeStore;
use formation_store::contract::import::{ImportManifest, ImportPreview, ImportRoom};
use serde::Serialize;

use crate::composition;
use crate::runtime::Ctx;

/// One named source and optional confirmation of its exact preview.
pub struct ImportRequest {
    /// Legacy room directory name.
    pub room: String,
    /// Required fingerprint for a write.
    pub fingerprint: Option<String>,
    /// Explicit file selections from the frozen preview.
    pub evidence: Vec<String>,
}

/// Outcome of a read-only preview or confirmed publication.
#[derive(Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ImportOutcome {
    /// Read-only source inventory.
    Preview(ImportPreview),
    /// Durable historical publication manifest.
    Imported(ImportManifest),
}

pub(super) fn run(ctx: &Ctx<'_>, input: ImportRequest) -> Result<ImportOutcome, Error> {
    if composition::known_session(ctx.env)?.is_some() {
        return Err(Error::new(
            Kind::Refused,
            "room_import_operator_required",
            std::io::Error::other("historical import requires the local operator"),
        ));
    }
    let now = (ctx.clock)().unix_timestamp();
    let root = composition::formation_home(ctx.env)?;
    let Some(fingerprint) = input.fingerprint else {
        return HomeStore::preview_room_import(&root, &input.room, now).map(ImportOutcome::Preview);
    };
    let store = HomeStore::create(&root)?;
    store
        .import_room(&ImportRoom {
            room: &input.room,
            fingerprint: &fingerprint,
            evidence: &input.evidence,
            at: now,
        })
        .map(ImportOutcome::Imported)
}
