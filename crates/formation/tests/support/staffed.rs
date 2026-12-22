//! A group staffed from a compact JSON seat list, for tests of a running group.
//!
//! `group add` staffs whole units; a test that needs an exact chain of command writes its seats
//! through the store instead.

use formation_store::contract::{CloseGroup, GroupCloseKind, SessionId};
use formation_store::{GroupId, HomeStore, RosterSeat};
use serde_json::Value;
use std::path::Path;

/// Open group `id` under `home` when it is absent, and make `roster["seats"]` its applied roster,
/// recorded as applied by the first colonel.
pub(crate) fn apply(home: &Path, id: &str, roster: &Value) {
    let seats: Vec<RosterSeat> = roster["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(seat)
        .collect();
    let colonel = seats
        .iter()
        .find(|seat| seat.role == "colonel")
        .map(|seat| seat.name.clone());
    write(home, id, |tx| {
        tx.roster()
            .apply_seats(&seats, 1, colonel.as_deref(), Some(2))
    });
}

/// Bind `seat` in group `id`, opening the group when it is absent. Without `session` the seat is
/// joined headless.
pub(crate) fn join(home: &Path, id: &str, seat: &str, session: Option<&str>) {
    let session = session.map(|session| SessionId::try_new(session).unwrap());
    write(home, id, |tx| {
        tx.seats().bind_at(seat, session.as_ref(), 1).map(|_| ())
    });
}

/// Write to group `id`, opening it when it is absent.
pub(crate) fn write(
    home: &Path,
    id: &str,
    change: impl FnOnce(&formation_store::GroupTx<'_>) -> Result<(), formation_core::Error>,
) {
    super::bare_group::open(home, id);
    HomeStore::open(home)
        .unwrap()
        .write_group(&GroupId::try_new(id).unwrap(), change)
        .unwrap();
}

fn seat(entry: &Value) -> RosterSeat {
    let text = |key: &str| entry[key].as_str().map(str::to_owned);
    RosterSeat {
        name: text("name").unwrap(),
        role: text("role").unwrap(),
        workspace: text("workspace"),
        workspaces: entry["workspaces"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|name| name.as_str().unwrap().to_owned())
            .collect(),
        reports_to: text("reports_to"),
        model: text("model"),
        effort: text("effort"),
        record: text("record"),
    }
}

/// Close group `id` as its colonel, at its current revision.
pub(crate) fn close(home: &Path, id: &str, colonel: &str) {
    let group = GroupId::try_new(id).unwrap();
    let store = HomeStore::open(home).unwrap();
    let revision = store
        .read()
        .unwrap()
        .group(&group)
        .unwrap()
        .record()
        .revision;
    let change = CloseGroup {
        expected_revision: revision,
        kind: GroupCloseKind::Verified,
        actor: Some(colonel),
        reason: "fixture",
        successors: &[],
        at: 2,
        affected_ids: &[],
        evidence_refs: &[],
    };
    store
        .write(|tx| tx.groups().close(&group, &change))
        .unwrap();
}

/// The receipts waiting for `seat`, read from the store: a closed group takes no seat's read.
pub(crate) fn unread(home: &Path, id: &str, seat: &str) -> Vec<i64> {
    let snapshot = HomeStore::open(home).unwrap().read().unwrap();
    let group = snapshot.group(&GroupId::try_new(id).unwrap()).unwrap();
    let messages = group.messages().unread(seat).unwrap();
    messages
        .into_iter()
        .map(|message| message.receipt)
        .collect()
}
