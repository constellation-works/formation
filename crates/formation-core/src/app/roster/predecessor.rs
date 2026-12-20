//! Select an unambiguous historical source and preserve its opening-time identity.

use cw_base::{Error, Kind};
use formation_store::contract::GroupLifecycle;
use formation_store::contract::handoff::OpeningPredecessor;
use formation_store::contract::roster::UnitKind;
use formation_store::{GroupId, HomeSnapshot};
use serde::Serialize;
use std::collections::BTreeSet;

use super::plan::ExpandedPlan;
use crate::{Env, composition};

/// Pinned source and its document availability, without report bodies or authority.
#[derive(Clone, Debug, Serialize)]
pub struct PredecessorBrief {
    /// Stable original group and closure revision.
    #[serde(flatten)]
    pub source: OpeningPredecessor,
    /// Whether the originating group has a frozen handoff document.
    pub handoff_available: bool,
}

pub(super) fn choose(
    env: &Env,
    snapshot: Option<&HomeSnapshot>,
    explicit: Option<&GroupId>,
    plan: &ExpandedPlan,
) -> Result<Option<OpeningPredecessor>, Error> {
    if let Some(id) = explicit {
        return explicit_source(env, snapshot, id).map(Some);
    }
    let Some(snapshot) = snapshot else {
        return Ok(None);
    };
    let battalion = plan
        .units
        .iter()
        .find(|unit| unit.kind == UnitKind::Battalion)
        .map(|unit| unit.id.as_str());
    let repositories = plan
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Platoon)
        .filter_map(|unit| unit.repo.as_deref())
        .collect::<BTreeSet<_>>();
    if repositories.is_empty() {
        return Ok(None);
    }
    let mut candidates = Vec::new();
    let mut inherited = BTreeSet::new();
    for record in snapshot
        .groups()
        .list()?
        .into_iter()
        .filter(|record| matches!(record.lifecycle, GroupLifecycle::Closed(_)))
    {
        let units = snapshot.group(&record.id)?.units()?;
        let command_matches = units.iter().any(|unit| {
            unit.kind == UnitKind::Battalion && Some(unit.unit_id.as_str()) == battalion
        });
        let covered = units
            .iter()
            .filter(|unit| unit.kind == UnitKind::Platoon)
            .filter_map(|unit| unit.repo.as_deref())
            .collect::<BTreeSet<_>>();
        if command_matches && covered == repositories {
            if let Some(source) = snapshot.predecessor(&record.id)? {
                inherited.insert(source.group);
            }
            candidates.push(OpeningPredecessor {
                group: record.id,
                revision: Some(record.revision),
            });
        }
    }
    candidates.retain(|candidate| !inherited.contains(&candidate.group));
    match candidates.len() {
        0 => Ok(None),
        1 => Ok(candidates.pop()),
        _ => Err(refusal(
            "multiple closed groups match this command; use --from to select one",
        )),
    }
}

pub(super) fn brief(
    snapshot: &HomeSnapshot,
    group: &GroupId,
) -> Result<Option<PredecessorBrief>, Error> {
    let Some(source) = snapshot.predecessor(group)? else {
        return Ok(None);
    };
    let handoff_available = match source.revision {
        Some(revision) => snapshot
            .group(&source.group)?
            .handoff_archive()?
            .is_some_and(|archive| archive.revision == revision && !archive.drafts.is_empty()),
        None => false,
    };
    Ok(Some(PredecessorBrief {
        source,
        handoff_available,
    }))
}

fn explicit_source(
    env: &Env,
    snapshot: Option<&HomeSnapshot>,
    id: &GroupId,
) -> Result<OpeningPredecessor, Error> {
    if let Some(snapshot) = snapshot
        && let Some(record) = snapshot.groups().get(id)?
    {
        if !matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
            return Err(refusal("the selected predecessor is still open"));
        }
        return Ok(OpeningPredecessor {
            group: record.id,
            revision: Some(record.revision),
        });
    }
    match composition::legacy_room_closed(env, id)? {
        Some(true) => Ok(OpeningPredecessor {
            group: id.clone(),
            revision: None,
        }),
        Some(false) => Err(refusal("the selected legacy predecessor is still open")),
        None => Err(refusal("the selected predecessor was not found")),
    }
}

fn refusal(message: &str) -> Error {
    Error::new(
        Kind::Refused,
        "group_predecessor_refused",
        std::io::Error::other(message.to_owned()),
    )
}
