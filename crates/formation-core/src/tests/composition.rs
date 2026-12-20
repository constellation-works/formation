#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test reads fixture files back; production code reaches files through cw_fs"
)]

use formation_store::contract::{
    GROUP_FORMAT_VERSION, GroupIdentityRequest, OpenGroup, OpeningAttempt,
};
use formation_store::{GroupId, HomeStore, SessionId, Store};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::composition::{
    HookContext, JoinContext, compose_hook, compose_join, compose_optional_member,
    compose_optional_seat, resolve_admiral_room_in, test_env,
};

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(root: &Path, directory: &Path, entries: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                entries.insert(relative, None);
                visit(root, &path, entries);
            } else {
                entries.insert(relative, Some(std::fs::read(path).unwrap()));
            }
        }
    }

    let mut entries = BTreeMap::new();
    visit(root, root, &mut entries);
    entries
}

#[test]
fn resolving_one_active_room_reads_without_changing_home_files() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let room_path = home.join("rooms/trial");
    Store::create(&room_path)
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();

    let before = snapshot(&home);
    let room = resolve_admiral_room_in(&home).unwrap();

    assert_eq!(room, "trial");
    assert_eq!(snapshot(&home), before);
}

#[test]
fn centralized_target_resolution_covers_explicit_env_session_and_sole_terminal() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    Store::create(&home.join("rooms/trial"))
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();

    let before = snapshot(&home);

    // OptionalSeat (used by `roster show`) and OptionalMember both resolve the sole active
    // terminal group with zero writes.
    let terminal_env = test_env(&home, None, None, None, None, true, false);
    assert_eq!(
        compose_optional_seat(&terminal_env).unwrap().target_name(),
        "trial"
    );
    assert_eq!(
        compose_optional_member(&terminal_env)
            .unwrap()
            .target_name(),
        "trial"
    );

    // Unjoined agent session on a terminal must not fall back to the sole active terminal group.
    let unjoined_v2 = test_env(&home, None, None, None, Some("unjoined-sess"), true, true);
    let err = compose_optional_member(&unjoined_v2).err().unwrap();
    assert_eq!(err.code(), "room_required");
    assert!(err.to_string().contains("--group"), "{err}");

    // FORMATION_GROUP resolves cleanly; FORMATION_GROUP + FORMATION_ROOM refuses without writes.
    let group_env = test_env(&home, None, Some("trial"), None, None, false, true);
    assert_eq!(
        compose_optional_member(&group_env).unwrap().target_name(),
        "trial"
    );
    assert!(!group_env.uses_legacy_room_env());

    let conflict_env = test_env(&home, None, Some("trial"), Some("trial"), None, true, true);
    assert!(conflict_env.has_conflicting_group_env());
    let err = compose_optional_member(&conflict_env).err().unwrap();
    assert_eq!(err.code(), "group_selector_conflict");

    // Explicit CLI selector overrides conflicting env vars cleanly.
    let override_env = test_env(
        &home,
        Some("trial"),
        Some("other"),
        Some("another"),
        None,
        false,
        true,
    );
    assert!(!override_env.has_conflicting_group_env());
    assert_eq!(
        compose_optional_member(&override_env)
            .unwrap()
            .target_name(),
        "trial"
    );

    assert_eq!(snapshot(&home), before);
}

#[test]
fn home_join_and_hook_coexistence_rejects_conflicts_and_ambiguity() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    // Create a legacy room `legacy-room` with a bound session `legacy-sess` and pointer file.
    let legacy_sess = SessionId::try_new("legacy-sess").unwrap();
    let legacy_store = Store::create(&home.join("rooms/legacy-room")).unwrap();
    legacy_store
        .write(|tx| tx.seats().bind("chief", Some(&legacy_sess)).map(|_| ()))
        .unwrap();
    let legacy_route = Store::lock_session(&home.join("sessions"), &legacy_sess).unwrap();
    legacy_route.record("legacy-room").unwrap();
    drop(legacy_route);

    // V2 join refuses path targets, colliding legacy room names, and live legacy session routes.
    let path_env = test_env(&home, Some("./bad-path"), None, None, None, false, true);
    assert_eq!(
        compose_join(&path_env, "chief").err().unwrap().code(),
        "invalid_group_id"
    );

    let collide_room_env = test_env(
        &home,
        Some("legacy-room"),
        None,
        None,
        Some("fresh-v2-sess"),
        false,
        true,
    );
    assert_eq!(
        compose_join(&collide_room_env, "chief")
            .err()
            .unwrap()
            .code(),
        "legacy_room_conversion_refused"
    );

    let collide_sess_env = test_env(
        &home,
        Some("g-v2"),
        None,
        None,
        Some("legacy-sess"),
        false,
        true,
    );
    assert_eq!(
        compose_join(&collide_sess_env, "chief")
            .err()
            .unwrap()
            .code(),
        "session_route_conflict"
    );

    // Distinct v2 group and session compose against HomeStore with zero rooms/ or sessions/ writes.
    let v2_env = test_env(
        &home,
        Some("g-v2"),
        None,
        None,
        Some("v2-sess"),
        false,
        true,
    );
    let joined = compose_join(&v2_env, "chief").unwrap();
    let JoinContext::Home(home_join) = joined else {
        panic!("expected HomeJoinContext under cli_v2");
    };
    assert_eq!(home_join.group.as_str(), "g-v2");
    let v2_sess = SessionId::try_new("v2-sess").unwrap();
    let g_v2 = GroupId::try_new("g-v2").unwrap();
    let attempt = OpeningAttempt::try_new("att-comp-v2").unwrap();
    home_join
        .home
        .open_group(&OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt,
            identity: GroupIdentityRequest::Local(Some(&g_v2)),
            title: None,
            actor: Some("chief"),
            reason: "composition test",
            at: 100,
            affected_ids: &[],
            evidence_refs: &[],
        })
        .unwrap();
    home_join
        .home
        .write_group(&g_v2, |tx| {
            let _ = tx.seats().bind_at("chief", Some(&v2_sess), 100)?;
            Ok(())
        })
        .unwrap();
    assert!(!home.join("sessions/v2-sess").exists());
    assert!(!home.join("rooms/g-v2").exists());

    // Legacy v1 join refuses colliding home-DB group names and live home-DB session routes.
    let v1_collide_group = test_env(&home, Some("g-v2"), None, None, None, false, false);
    assert_eq!(
        compose_join(&v1_collide_group, "chief")
            .err()
            .unwrap()
            .code(),
        "group_identity_conflict"
    );
    let v1_collide_sess = test_env(
        &home,
        Some("other-room"),
        None,
        None,
        Some("v2-sess"),
        false,
        false,
    );
    assert_eq!(
        compose_join(&v1_collide_sess, "chief")
            .err()
            .unwrap()
            .code(),
        "session_route_conflict"
    );

    // Hook composition resolves home-DB routes and verified legacy pointers independently.
    let hook_env = test_env(&home, None, None, None, None, false, false);
    match compose_hook(&hook_env, "v2-sess").unwrap() {
        Some(HookContext::Home(ctx)) => {
            assert_eq!(ctx.group, g_v2);
            assert_eq!(ctx.seat, "chief");
            assert_eq!(ctx.generation, 1);
        }
        _ => panic!("expected HomeHookContext for v2-sess"),
    }
    match compose_hook(&hook_env, "legacy-sess").unwrap() {
        Some(HookContext::Legacy(ctx)) => assert_eq!(ctx.room, "legacy-room"),
        _ => panic!("expected Legacy HookContext for legacy-sess"),
    }

    // Ambiguous dual route (both home-DB route and verified legacy pointer) refuses cleanly.
    let ambig_sess = SessionId::try_new("ambig-sess").unwrap();
    legacy_store
        .write(|tx| tx.seats().bind("dup", Some(&ambig_sess)).map(|_| ()))
        .unwrap();
    let ambig_route = Store::lock_session(&home.join("sessions"), &ambig_sess).unwrap();
    ambig_route.record("legacy-room").unwrap();
    drop(ambig_route);
    HomeStore::open(&home)
        .unwrap()
        .write_group(&g_v2, |tx| {
            let _ = tx.seats().bind_at("dup", Some(&ambig_sess), 101)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        compose_hook(&hook_env, "ambig-sess").err().unwrap().code(),
        "ambiguous_session_route"
    );

    // Closing the legacy room makes its pointer stale (hook returns None for legacy-sess,
    // and ambig-sess now unambiguously resolves to the active home-DB route).
    legacy_store
        .write(|tx| tx.close_room(150, "chief"))
        .unwrap();
    assert!(compose_hook(&hook_env, "legacy-sess").unwrap().is_none());
    match compose_hook(&hook_env, "ambig-sess").unwrap() {
        Some(HookContext::Home(ctx)) => {
            assert_eq!(ctx.group, g_v2);
            assert_eq!(ctx.seat, "dup");
        }
        _ => panic!("closed legacy pointer must not block active home-DB route"),
    }
}

#[test]
fn terminal_v2_join_refusal_hints_name_a_group_id_not_a_path() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");

    // No active group: the hint must match the group-ID-only grammar `parse_group_id` accepts.
    let terminal_env = test_env(&home, None, None, None, None, true, true);
    let err = compose_join(&terminal_env, "worker").err().unwrap();
    assert_eq!(err.code(), "room_required");
    assert!(
        err.to_string()
            .contains("no group is active; pass --group <group-id> to create one"),
        "{err}"
    );
    assert!(!err.to_string().contains("NAME|PATH"), "{err}");

    // Two active groups: the refusal names both and still hints a group ID, not a path.
    for (group, attempt) in [("g-one", "att-comp-one"), ("g-two", "att-comp-two")] {
        let explicit_env = test_env(&home, Some(group), None, None, None, false, true);
        let joined = compose_join(&explicit_env, "chief").unwrap();
        let JoinContext::Home(home_join) = joined else {
            panic!("expected HomeJoinContext under cli_v2");
        };
        let group_id = GroupId::try_new(group).unwrap();
        let attempt = OpeningAttempt::try_new(attempt).unwrap();
        home_join
            .home
            .open_group(&OpenGroup {
                format_version: GROUP_FORMAT_VERSION,
                opening_attempt: &attempt,
                identity: GroupIdentityRequest::Local(Some(&group_id)),
                title: None,
                actor: Some("chief"),
                reason: "composition test",
                at: 100,
                affected_ids: &[],
                evidence_refs: &[],
            })
            .unwrap();
    }
    let err = compose_join(&terminal_env, "worker").err().unwrap();
    assert_eq!(err.code(), "room_required");
    assert!(
        err.to_string()
            .contains("multiple groups are active: g-one, g-two; pass --group <group-id>"),
        "{err}"
    );
    assert!(!err.to_string().contains("NAME|PATH"), "{err}");
}
