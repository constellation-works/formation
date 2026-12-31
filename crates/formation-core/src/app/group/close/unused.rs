//! Close a group that nothing was ever done in, on the general's plain confirmation.
//!
//! It needs no suspension and no inventory, because there is nothing to hand over. Any other group
//! takes the full close, and this module says what that needs.

use cw_base::{Error, Kind};
use formation_store::contract::{
    CloseGroup, GENERAL, GroupCloseKind, GroupLifecycle, GroupRecord, GroupUse, rfc3339,
};
use formation_store::{GroupId, GroupSnapshot, HomeStore};
use serde::Serialize;
use std::time::Duration;

use super::{ClosedGroup, FencePort, refusal};
use crate::app::roster::{Outcome, staffing};
use crate::composition;
use crate::runtime::Ctx;

const REASON: &str = "unused: no seat was held and no work was recorded";

/// A close that names no complete inventory.
pub struct PlainCloseRequest {
    /// Group ID.
    pub group: String,
    /// Whether the caller confirmed the close.
    pub confirm: bool,
    /// Whether the caller passed some, but not all, of what a full close needs.
    pub partial: bool,
    /// Read-only host port for the external admission fence.
    pub host: Box<dyn FencePort>,
}

/// An unused group that a plain confirmation closes.
#[derive(Serialize)]
pub struct UnusedGroup {
    /// Group ID.
    pub group: String,
    /// Current revision.
    pub revision: u64,
    /// When the group opened.
    pub opened_at: Option<String>,
    /// Who opened it, if known.
    pub opened_by: Option<String>,
    /// Planned or retired seats, none of them held.
    pub seats: Vec<String>,
    /// Always false: a preview changes nothing.
    pub closed: bool,
}

pub(in crate::app::roster) fn run(
    ctx: &Ctx<'_>,
    request: &PlainCloseRequest,
) -> Result<Outcome, Error> {
    let id = GroupId::try_new(request.group.as_str()).map_err(|_| refusal("invalid group ID"))?;
    let general = composition::known_session(ctx.env)?.is_none() && ctx.env.is_terminal();
    let store = staffing::existing_group(ctx.env, &id)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&id)?;
    if matches!(group.record().lifecycle, GroupLifecycle::Closed(_)) {
        return Err(refusal("group is already closed"));
    }
    let record = group.record().clone();
    let uses = uses(&store, &group, ctx)?;
    let seats = seats(&group)?;
    drop(snapshot);
    let checker = request.host.installed()?;
    if !uses.is_empty() || checker || !general || request.partial {
        return Err(full_close(&record, &uses, checker, general));
    }
    if !request.confirm {
        return Ok(Outcome::GroupUnused(UnusedGroup {
            group: id.to_string(),
            revision: record.revision,
            opened_at: rfc3339(record.opened_at),
            opened_by: record.opened_by,
            seats,
            closed: false,
        }));
    }

    // Everything is read again where it can no longer change before the archive commits.
    let archived = store.write(|tx| {
        let scope = tx.group(&id)?;
        let group = scope.snapshot()?;
        let record = group.record();
        let uses = self::uses(&store, &group, ctx)?;
        if !uses.is_empty() {
            return Err(full_close(record, &uses, checker, general));
        }
        tx.groups().close(
            &id,
            &CloseGroup {
                expected_revision: record.revision,
                kind: GroupCloseKind::Verified,
                at: (ctx.clock)().unix_timestamp(),
                actor: Some(GENERAL),
                reason: REASON,
                successors: &[],
                affected_ids: &scope.seats().all_names()?,
                evidence_refs: &[],
            },
        )
    })?;
    // A deferred passive checkpoint cannot invalidate the archive.
    let _ = store.maintain_wal_passive(Duration::ZERO);
    let GroupLifecycle::Closed(closure) = archived.lifecycle else {
        return Err(refusal("close did not produce an archive"));
    };
    Ok(Outcome::GroupClosed(ClosedGroup {
        group: id.to_string(),
        revision: archived.revision,
        closure,
        evidence: Vec::new(),
    }))
}

/// What was done in the group, its folder included. A folder that cannot be read counts.
fn uses(
    store: &HomeStore,
    group: &GroupSnapshot<'_>,
    ctx: &Ctx<'_>,
) -> Result<Vec<GroupUse>, Error> {
    let mut uses = group.uses((ctx.clock)().unix_timestamp())?;
    match store.has_saved_files(group.group_id()) {
        Ok(false) => {}
        Ok(true) => uses.push(GroupUse {
            what: "saved file".to_owned(),
            count: Some(1),
            first: None,
        }),
        Err(_) => uses.push(GroupUse {
            what: "group folder".to_owned(),
            count: None,
            first: None,
        }),
    }
    Ok(uses)
}

fn seats(group: &GroupSnapshot<'_>) -> Result<Vec<String>, Error> {
    Ok(group
        .roster()
        .seats()?
        .into_iter()
        .map(|seat| seat.name)
        .collect())
}

/// Say why the plain close does not apply, what the full one needs and what to run next. A group
/// nobody used is the one case where the plain close applies, so a full-close flag there is refused
/// with its own code and names the plain command.
fn full_close(record: &GroupRecord, uses: &[GroupUse], checker: bool, general: bool) -> Error {
    let (id, revision) = (&record.id, record.revision);
    let found = if !uses.is_empty() {
        let list = uses.iter().map(describe).collect::<Vec<_>>().join(", ");
        format!("group {id} was used ({list}), so it needs the full close")
    } else if checker {
        format!(
            "group {id} was never used, but this host has a close fence checker, so it needs the full close"
        )
    } else if !general {
        format!(
            "group {id} was never used, and only the general, from a terminal without an agent session, can close it without an inventory"
        )
    } else {
        return Error::new(
            Kind::Refused,
            "plain_close_required",
            std::io::Error::other(format!(
                "group {id} was never used. Close it with: formation group close {id} --confirm"
            )),
        );
    };
    let next = match record.lifecycle {
        GroupLifecycle::Closed(_) => return refusal("group is already closed"),
        GroupLifecycle::Active => {
            format!("Suspend it first: formation group update {id} --revision {revision} --suspend")
        }
        GroupLifecycle::Suspended(_) => format!(
            "Save the inventory from the colonel's chat: formation group close {id} --revision \
             {revision} --inventory-file inventory.json. Then close it: formation group close \
             {id} --revision {revision} --inventory <artifact-id> --confirm"
        ),
    };
    error(format!(
        "{found}. --revision is the group's revision once it is suspended (now {revision}, {}), \
         and --inventory is the ID of the saved list of what is finished and what is handed \
         over. {next}",
        record.lifecycle.state().as_str(),
    ))
}

fn describe(entry: &GroupUse) -> String {
    match (entry.count, &entry.first) {
        (Some(1), Some(first)) => first.clone(),
        (Some(count), Some(first)) => format!("{first}, and {} more", count - 1),
        (Some(count), None) => format!("{}: {count}", entry.what),
        (None, _) => format!("{}: cannot be read", entry.what),
    }
}

fn error(message: String) -> Error {
    Error::new(
        Kind::Refused,
        "full_close_required",
        std::io::Error::other(message),
    )
}
