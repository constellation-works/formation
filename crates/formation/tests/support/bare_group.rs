//! A version 2 group with no plan, for tests that need only a joined seat.

/// Open the bare active version 2 group `id` under the Formation home `home`; repeating it keeps
/// the same group.
///
/// `mail join` never creates a group; a test that needs only a joined seat opens one here instead
/// of staging a full plan.
pub(crate) fn open(home: &std::path::Path, id: &str) {
    use formation_store::contract::{
        GROUP_FORMAT_VERSION, GroupIdentityRequest, OpenGroup, OpeningAttempt,
    };
    use formation_store::{GroupId, HomeStore};

    let store = HomeStore::create(home).unwrap();
    let group = GroupId::try_new(id).unwrap();
    let attempt = OpeningAttempt::try_new(format!("fixture-{id}")).unwrap();
    let _ = store
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Local(Some(&group)),
            title: None,
            actor: None,
            reason: "fixture",
            at: 1,
            affected_ids: &[],
            evidence_refs: &[],
        })
        .unwrap();
}
