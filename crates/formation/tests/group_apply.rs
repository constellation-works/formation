//! Unit and private synchronization when applying a group plan.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/evidence.rs"]
mod evidence;
#[path = "support/group.rs"]
mod group;
#[allow(dead_code, reason = "this crate uses the stdin helper")]
mod support;

use serde_json::{Value, json};

use group::Home;

#[test]
fn group_apply_syncs_updated_planned_units_and_enforces_in_unit_add() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "orbit-squad-1",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    // 1. Update provider, repo and commander_seat on unjoined planned platoon `orbit`.
    let updated = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit-v2",
                "provider": "claude",
                "mode": "attack",
                "seat": "orbit-lead"
            },
            {
                "id": "orbit-squad-1",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-1"
            }
        ]
    }))
    .unwrap();

    // Preview must not mutate persisted group_unit rows.
    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &updated,
    );
    assert_eq!(preview["confirm_required"], true);
    let before = home.ok(&["unit", "show", "orbit", "--group", "g-23", "--json"], b"");
    assert_eq!(before["provider"], "codex");
    assert_eq!(before["parent"], "tools");
    assert_eq!(before["repo"], "orbit");
    assert_eq!(before["commander"], "orbit-lt");

    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &updated,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 2);

    let orbit = home.ok(&["unit", "show", "orbit", "--group", "g-23", "--json"], b"");
    assert_eq!(orbit["provider"], "claude");
    assert_eq!(orbit["parent"], "tools");
    assert_eq!(orbit["repo"], "orbit-v2");
    assert_eq!(orbit["commander"], "orbit-lead");
    assert_eq!(orbit["mode"], "attack");

    let squad1 = home.ok(
        &["unit", "show", "orbit-squad-1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(squad1["provider"], "claude");
    assert_eq!(squad1["repo"], "orbit-v2");

    // unit add squad must enforce the updated provider, parent superior, repo and commander seat.
    home.refused(
        &[
            "unit",
            "add",
            "squad",
            "feat-wrong-provider",
            "--parent",
            "orbit",
            "--provider",
            "codex",
            "--via",
            "tools-capt",
            "--scope",
            "src/a",
            "--reason",
            "verify provider",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "mixed_platoon_provider",
    );
    home.refused(
        &[
            "unit",
            "add",
            "squad",
            "feat-wrong-via",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--via",
            "0-colonel",
            "--scope",
            "src/a",
            "--reason",
            "verify superior",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "invalid_superior",
    );
    home.refused(
        &[
            "unit",
            "add",
            "squad",
            "feat-missing-via",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--scope",
            "src/a",
            "--reason",
            "verify superior required",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "superior_required",
    );

    let added = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "feat-ok",
            "--parent",
            "orbit",
            "--provider",
            "claude",
            "--via",
            "tools-capt",
            "--scope",
            "src/a",
            "--reason",
            "verify updated fields",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added["provider"], "claude");
    assert_eq!(added["repo"], "orbit-v2");
    assert_eq!(added["via"], "tools-capt");
    assert_eq!(added["temporary"], false);
    assert_eq!(added["seats"][0]["reports_to"], "orbit-lead");

    // Plan edits must use the same handoff as the dedicated command even with identical seats.
    let mode_only = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "canon",
                "kind": "platoon",
                "parent": "tools",
                "repo": "canon",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit-v2",
                "provider": "claude",
                "mode": "defend",
                "seat": "orbit-lead"
            },
            {
                "id": "orbit-squad-1",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-1"
            },
            {
                "id": "feat-ok",
                "kind": "squad",
                "parent": "orbit",
                "seat": "orbit-sgt-2"
            }
        ]
    }))
    .unwrap();
    let mut moved: Value = serde_json::from_slice(&mode_only).unwrap();
    moved["units"][3]["parent"] = json!("hq");
    moved["units"][3]["mode"] = json!("attack");
    let parent_only = serde_json::to_vec(&moved).unwrap();
    for proposal in [&mode_only, &parent_only] {
        let mut args = vec!["group", "apply", "g-23", "--revision", "3", "--json"];
        home.refused(&args, proposal, "handoff_required");
        args.push("--confirm");
        home.refused(&args, proposal, "handoff_required");
    }
    let unchanged = home.ok(&["unit", "show", "orbit", "--group", "g-23", "--json"], b"");
    assert_eq!(unchanged["mode"], "attack");
    assert_eq!(unchanged["parent"], "tools");

    let temp_squad = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "feat-temp",
            "--parent",
            "canon",
            "--via",
            "tools-capt",
            "--scope",
            "src/b",
            "--reason",
            "defend mode temp help",
            "--exit-condition",
            "done",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(temp_squad["temporary"], true);
}

#[test]
fn group_apply_removes_unjoined_units_and_privates_without_ghost_blockers() {
    let home = Home::new();
    let full = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "p1",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p1",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "p1-s1",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-1",
                "privates": [{ "id": "p1-h1" }]
            },
            {
                "id": "p1-s2",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-2",
                "privates": [{ "id": "p1-h2" }]
            },
            {
                "id": "p2",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p2",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "p3",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p3",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "p4",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p4",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &full);

    // 1. Removing only a private helper commits cleanly and updates unit show.
    let drop_private = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "p1",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p1",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "p1-s1",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-1",
                "privates": []
            },
            {
                "id": "p1-s2",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-2",
                "privates": [{ "id": "p1-h2" }]
            },
            {
                "id": "p2",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p2",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "p3",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p3",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "p4",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p4",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let priv_preview = home.ok(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &drop_private,
    );
    assert_eq!(priv_preview["applied"], false);
    assert_eq!(priv_preview["confirm_required"], true);
    let priv_applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &drop_private,
    );
    assert_eq!(priv_applied["applied"], true);
    assert_eq!(priv_applied["revision"], 2);
    let s1 = home.ok(&["unit", "show", "p1-s1", "--group", "g-23", "--json"], b"");
    assert_eq!(s1["privates"], json!([]));
    assert_eq!(s1["member_count"], 1);

    // 2. Removing unjoined planned squad `p1-s2` (with private `p1-h2`) and platoon `p4`
    // clears them from unit list/show, unblocks retiring `p1`, and frees company_platoon_limit.
    let reduced = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            { "id": "tools", "kind": "company", "parent": "hq" },
            {
                "id": "p1",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p1",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "p1-s1",
                "kind": "squad",
                "parent": "p1",
                "seat": "p1-sgt-1"
            },
            {
                "id": "p2",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p2",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "p3",
                "kind": "platoon",
                "parent": "tools",
                "repo": "p3",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let removed = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &reduced,
    );
    assert_eq!(removed["applied"], true);
    assert_eq!(removed["revision"], 3);
    assert_eq!(removed["removed"], json!(["p1-sgt-2", "p4-lt"]));

    let listed = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let ids: Vec<&str> = listed["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| unit["id"].as_str().unwrap())
        .collect();
    assert!(
        !ids.contains(&"p1-s2"),
        "removed squad still listed: {ids:?}"
    );
    assert!(
        !ids.contains(&"p4"),
        "removed platoon still listed: {ids:?}"
    );

    home.refused(
        &["unit", "show", "p1-s2", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "p4", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );

    // Adding `p5` succeeds (count goes 3 -> 4), proving removed `p4` does not count against
    // company_platoon_limit.
    let added_p5 = home.ok(
        &[
            "unit",
            "add",
            "platoon",
            "p5",
            "--parent",
            "tools",
            "--via",
            "tools-capt",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added_p5["outcome"], "created");
    assert_eq!(added_p5["unit"], "p5");

    // Retiring attack platoon `p1` now succeeds (no ghost active squad `p1-s2`), freeing a slot.
    let retired = home.ok(
        &[
            "unit",
            "retire",
            "platoon",
            "p1",
            "--confirm",
            "--claims",
            "all claims handed to tools-capt",
            "--evidence",
            "verified-handoff",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no active helpers",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["unit"], "p1");
    assert_eq!(retired["retired_units"], json!(["p1-s1", "p1"]));

    // Reusing removed ID `p4` succeeds and does not hit unit_conflict.
    let readded = home.ok(
        &[
            "unit",
            "add",
            "platoon",
            "p4",
            "--parent",
            "tools",
            "--via",
            "tools-capt",
            "--provider",
            "claude",
            "--mode",
            "defend",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(readded["outcome"], "created");
    assert_eq!(readded["unit"], "p4");

    // A removed private helper ID can also be reused via unit add squad.
    let readded_squad = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "p1-s2",
            "--parent",
            "p2",
            "--via",
            "tools-capt",
            "--scope",
            "src/reused",
            "--reason",
            "reuse removed squad and private id",
            "--exit-condition",
            "done",
            "--private",
            "p1-h2",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(readded_squad["outcome"], "created");
    assert_eq!(readded_squad["unit"], "p1-s2");
    assert_eq!(readded_squad["privates"][0]["id"], "p1-h2");
}

#[test]
fn group_apply_preserves_retired_units_and_reconciled_privates() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    let retired = home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "alpha-s1",
            "--confirm",
            "--claims",
            "claims returned to alpha-lt",
            "--evidence",
            "handoff-1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "collected alpha-h1 summary",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired["unit"], "alpha-s1");
    assert_eq!(retired["reconciled_privates"], json!(["alpha-h1"]));

    let before_retired = home.ok(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(before_retired["active"], false);
    assert_eq!(before_retired["privates"][0]["status"], "reconciled");
    assert_eq!(
        before_retired["privates"][0]["result_summary"],
        "collected alpha-h1 summary"
    );

    // 1. Unrelated group apply preserves retired unit and reconciled private untouched.
    let unrelated = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &unrelated,
    );
    assert_eq!(applied["applied"], true);
    let after_unrelated = home.ok(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after_unrelated, before_retired);

    // 2. Re-introducing retired unit/private IDs in a plan with a fresh seat name must not
    // overwrite or reactivate them.
    let reintroduced = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-new"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let reapplied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "3",
            "--confirm",
            "--json",
        ],
        &reintroduced,
    );
    assert_eq!(reapplied["applied"], true);
    let after_reintro = home.ok(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after_reintro["active"], false);
    assert_eq!(after_reintro["retired_at"], before_retired["retired_at"]);
    assert_eq!(after_reintro["commander"], before_retired["commander"]);
    assert_eq!(after_reintro["pickup"], before_retired["pickup"]);
    assert_eq!(after_reintro["privates"][0]["status"], "reconciled");
    assert_eq!(
        after_reintro["privates"][0]["result_summary"],
        "collected alpha-h1 summary"
    );
    assert_eq!(after_reintro["privates"][0]["squad"], "alpha-s1");
    let alpha_s2 = home.ok(
        &["unit", "show", "alpha-s2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(alpha_s2["privates"], json!([]));
}

#[test]
fn group_apply_refuses_moving_joined_seat_to_another_unit_and_allows_unjoined() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);
    home.join("alpha-lt", "sess-alpha-lt");
    home.join("alpha-sgt-1", "sess-alpha-sgt-1");

    // 1. Moving a joined sergeant to a new squad in the same platoon is refused on both preview
    // and confirm.
    let move_sgt_same_platoon = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &move_sgt_same_platoon,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_sgt_same_platoon,
        "membership_lifecycle",
    );

    // 2. Moving a joined sergeant to a new squad under another platoon is also refused.
    let move_sgt_other_platoon = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_sgt_other_platoon,
        "membership_lifecycle",
    );

    // 3. Moving a joined lieutenant from a removed platoon to a new platoon of the same rank is
    // refused on both preview and confirm.
    let move_lt = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "codex",
                "mode": "attack",
                "seat": "alpha-lt"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", "1", "--json"],
        &move_lt,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_lt,
        "membership_lifecycle",
    );

    // No ghost or duplicate-commander units were created and revision stays 1.
    assert_eq!(home.show("g-23")["revision"], 1);
    let listed = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let ids: Vec<&str> = listed["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| unit["id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&"alpha-s2"), "{ids:?}");
    assert!(!ids.contains(&"beta-s1"), "{ids:?}");
    assert!(!ids.contains(&"gamma"), "{ids:?}");
    assert!(ids.contains(&"alpha"), "{ids:?}");
    assert!(ids.contains(&"alpha-s1"), "{ids:?}");

    // 4. Moving unjoined seats (delta-lt and delta-sgt-1) to new units of the same rank still
    // succeeds cleanly without leaving ghost units.
    let move_unjoined = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "claude",
                "mode": "attack",
                "seat": "delta-lt"
            },
            {
                "id": "delta-s2",
                "kind": "squad",
                "parent": "epsilon",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "1",
            "--confirm",
            "--json",
        ],
        &move_unjoined,
    );
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["revision"], 2);
    home.refused(
        &["unit", "show", "delta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "delta-s1", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    let epsilon = home.ok(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(epsilon["commander"], "delta-lt");
    let delta_s2 = home.ok(
        &["unit", "show", "delta-s2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(delta_s2["commander"], "delta-sgt-1");
    assert_eq!(delta_s2["parent"], "epsilon");
}

#[test]
fn group_apply_preserves_parent_of_retained_child_and_cleans_private_moved_to_retired_squad() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "alpha-s1",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-1",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "alpha-s2",
                "kind": "squad",
                "parent": "alpha",
                "seat": "alpha-sgt-2"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-1",
                "privates": [{ "id": "beta-h1" }]
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    let retired_beta_s1 = home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "beta-s1",
            "--confirm",
            "--claims",
            "claims handed to beta-lt",
            "--evidence",
            "handoff-beta-s1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "collected beta-h1",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired_beta_s1["unit"], "beta-s1");
    let beta_s1_before = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );

    // 1. Moving active private `alpha-h1` from removed active squad `alpha-s1` to retired squad
    // `beta-s1` while removing unjoined parent platoon `alpha` deletes `alpha-h1`, `alpha-s1`,
    // `alpha-s2`, and `alpha` without leaving an orphaned active squad or modifying `beta-s1`.
    let move_private_to_retired = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-new",
                "privates": [{ "id": "alpha-h1" }]
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let applied_1 = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            "2",
            "--confirm",
            "--json",
        ],
        &move_private_to_retired,
    );
    assert_eq!(applied_1["applied"], true);
    assert_eq!(applied_1["revision"], 3);
    home.refused(
        &["unit", "show", "alpha-s1", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "alpha", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    let beta_s1_after = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1_after, beta_s1_before);

    // 2. Removing unjoined parent platoon `gamma` alongside an active child squad `gamma-extra`
    // whose own delete declines (reconciled private still referencing it) preserves `gamma` so
    // `gamma-extra` is never orphaned and can still retire. Removing unjoined parent platoon `beta`
    // while retired child `beta-s1` references it also preserves `beta`.
    let added_extra = home.ok(
        &[
            "unit",
            "add",
            "squad",
            "gamma-extra",
            "--parent",
            "gamma",
            "--via",
            "0-colonel",
            "--scope",
            "src/extra",
            "--reason",
            "retained active child",
            "--exit-condition",
            "done",
            "--private",
            "gamma-h-extra",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added_extra["outcome"], "created");
    assert_eq!(added_extra["parent"], "gamma");
    home.sql(
        "UPDATE group_unit_private
            SET status = 'reconciled', reconciled_at = 1, result_summary = 'retained'
          WHERE group_id = 'g-23' AND private_id = 'gamma-h-extra';",
    );
    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();

    let remove_parents = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" }
        ]
    }))
    .unwrap();
    let applied_2 = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &remove_parents,
    );
    assert_eq!(applied_2["applied"], true);

    let gamma = home.ok(&["unit", "show", "gamma", "--group", "g-23", "--json"], b"");
    assert_eq!(gamma["active"], true);
    let gamma_extra = home.ok(
        &["unit", "show", "gamma-extra", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(gamma_extra["active"], true);
    assert_eq!(gamma_extra["parent"], "gamma");

    let retired_extra = home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "gamma-extra",
            "--confirm",
            "--claims",
            "claims returned to 0-colonel",
            "--evidence",
            "handoff-gamma-extra",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no helpers",
            "--pickup-by",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(retired_extra["unit"], "gamma-extra");

    // Retired child `beta-s1` still resolves its parent `beta`, and unjoined `beta-s2` was removed.
    let beta = home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b"");
    assert_eq!(beta["active"], true);
    let beta_s1_final = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1_final["parent"], "beta");
    assert_eq!(beta_s1_final["active"], false);
    home.refused(
        &["unit", "show", "beta-s2", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
}

#[test]
fn group_apply_refuses_moving_unjoined_commander_from_retained_parent() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-1"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "beta-s1",
            "--confirm",
            "--claims",
            "claims returned to beta-lt",
            "--evidence",
            "handoff-beta-s1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no helpers",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.sql(
        "UPDATE group_unit_private
            SET status = 'reconciled', reconciled_at = 1, result_summary = 'retained'
          WHERE group_id = 'g-23' AND private_id = 'gamma-h1';",
    );

    let group_before = home.show("g-23");
    let units_before = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let rev = group_before["revision"].as_u64().unwrap().to_string();

    // 1. Removing `beta` (retained because retired `beta-s1` still points to it) and `beta-s2`
    // while moving unjoined `beta-lt` to new defend platoon `epsilon` is refused on preview and
    // confirm.
    let move_to_new = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_to_new,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_to_new,
        "membership_lifecycle",
    );

    // 2. Moving `beta-lt` onto an existing active platoon (`alpha`) is also refused.
    let move_to_existing = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_to_existing,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_to_existing,
        "membership_lifecycle",
    );

    // 3. Removing `gamma` whose child squad `gamma-s1` is retained by a reconciled private while
    // moving unjoined `gamma-lt` to new platoon `zeta` is refused on preview and confirm.
    let move_indirect_parent = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "zeta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "zeta",
                "provider": "claude",
                "mode": "defend",
                "seat": "gamma-lt"
            },
            {
                "id": "delta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_indirect_parent,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_indirect_parent,
        "membership_lifecycle",
    );

    // Refused previews and confirms leave the prior revision, plan digest, and unit state intact,
    // and retained child `beta-s1` still resolves parent `beta`.
    assert_eq!(home.show("g-23")["revision"], group_before["revision"]);
    assert_eq!(
        home.show("g-23")["plan_digest"],
        group_before["plan_digest"]
    );
    let units_after_refusal = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(units_after_refusal, units_before);
    let beta = home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b"");
    assert_eq!(beta["active"], true);
    assert_eq!(beta["commander"], "beta-lt");
    let beta_s1 = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1["active"], false);
    assert_eq!(beta_s1["parent"], "beta");
    home.refused(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "zeta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );

    // 4. An unjoined commander move with no retained parent (`delta-lt` from `delta` to
    // `delta-next`, and reparenting sole unjoined child `delta-s1` to `delta-next`) still succeeds.
    let move_unretained = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            },
            {
                "id": "delta-next",
                "kind": "platoon",
                "parent": "hq",
                "repo": "delta-next",
                "provider": "claude",
                "mode": "attack",
                "seat": "delta-lt"
            },
            {
                "id": "delta-s1",
                "kind": "squad",
                "parent": "delta-next",
                "seat": "delta-sgt-1"
            }
        ]
    }))
    .unwrap();
    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &move_unretained,
    );
    assert_eq!(preview["confirm_required"], true);
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &move_unretained,
    );
    assert_eq!(applied["applied"], true);
    home.refused(
        &["unit", "show", "delta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    let delta_next = home.ok(
        &["unit", "show", "delta-next", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(delta_next["active"], true);
    assert_eq!(delta_next["commander"], "delta-lt");
    let delta_s1 = home.ok(
        &["unit", "show", "delta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(delta_s1["active"], true);
    assert_eq!(delta_s1["parent"], "delta-next");
}

#[test]
fn group_apply_refuses_reusing_commander_from_previously_retained_parent() {
    let home = Home::new();
    let initial = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "beta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "beta",
                "provider": "codex",
                "mode": "attack"
            },
            {
                "id": "beta-s1",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-1"
            },
            {
                "id": "beta-s2",
                "kind": "squad",
                "parent": "beta",
                "seat": "beta-sgt-2"
            },
            {
                "id": "gamma",
                "kind": "platoon",
                "parent": "hq",
                "repo": "gamma",
                "provider": "claude",
                "mode": "attack"
            },
            {
                "id": "gamma-s1",
                "kind": "squad",
                "parent": "gamma",
                "seat": "gamma-sgt-1",
                "privates": [{ "id": "gamma-h1" }]
            }
        ]
    }))
    .unwrap();
    home.open("opening-1", &initial);

    home.ok(
        &[
            "unit",
            "retire",
            "squad",
            "beta-s1",
            "--confirm",
            "--claims",
            "claims returned to beta-lt",
            "--evidence",
            "handoff-beta-s1",
            "--worktree",
            "clean worktree",
            "--helper-results",
            "no helpers",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.sql(
        "UPDATE group_unit_private
            SET status = 'reconciled', reconciled_at = 1, result_summary = 'retained'
          WHERE group_id = 'g-23' AND private_id = 'gamma-h1';",
    );

    // First apply removes `beta`, `beta-s2`, `gamma`, and `gamma-s1` from the plan without
    // reassigning their unjoined commanders. `beta` stays active because retired `beta-s1`
    // points to it, and `gamma` stays active because `gamma-s1` has a reconciled private.
    let drop_retained = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let rev_before_drop = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let dropped = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev_before_drop,
            "--confirm",
            "--json",
        ],
        &drop_retained,
    );
    assert_eq!(dropped["applied"], true);

    let group_before = home.show("g-23");
    let units_before = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    let rev = group_before["revision"].as_u64().unwrap().to_string();
    let beta_before = home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b"");
    assert_eq!(beta_before["active"], true);
    assert_eq!(beta_before["commander"], "beta-lt");
    let gamma_before = home.ok(&["unit", "show", "gamma", "--group", "g-23", "--json"], b"");
    assert_eq!(gamma_before["active"], true);
    assert_eq!(gamma_before["commander"], "gamma-lt");
    let alpha_before = home.ok(&["unit", "show", "alpha", "--group", "g-23", "--json"], b"");
    assert_eq!(alpha_before["active"], true);
    assert_eq!(alpha_before["commander"], "alpha-lt");

    // 1. Reusing `beta-lt` on a new active unit (`epsilon`) is refused on preview and confirm.
    let reuse_on_new = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &reuse_on_new,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &reuse_on_new,
        "membership_lifecycle",
    );

    // 2. Reusing `beta-lt` on an existing active unit (`alpha`) is also refused.
    let reuse_on_existing = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend",
                "seat": "beta-lt"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &reuse_on_existing,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &reuse_on_existing,
        "membership_lifecycle",
    );

    // 3. Reusing `gamma-lt` from a previously retained indirect parent (`gamma`) is also refused.
    let reuse_indirect = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "zeta",
                "kind": "platoon",
                "parent": "hq",
                "repo": "zeta",
                "provider": "claude",
                "mode": "defend",
                "seat": "gamma-lt"
            }
        ]
    }))
    .unwrap();
    home.refused(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &reuse_indirect,
        "membership_lifecycle",
    );
    home.refused(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &reuse_indirect,
        "membership_lifecycle",
    );

    // Refused previews and confirms leave the prior revision, plan digest, and unit state intact,
    // and retained children still resolve their parents.
    assert_eq!(home.show("g-23")["revision"], group_before["revision"]);
    assert_eq!(
        home.show("g-23")["plan_digest"],
        group_before["plan_digest"]
    );
    let units_after = home.ok(
        &["unit", "list", "--deployed", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(units_after, units_before);
    assert_eq!(
        home.ok(&["unit", "show", "beta", "--group", "g-23", "--json"], b""),
        beta_before
    );
    assert_eq!(
        home.ok(&["unit", "show", "gamma", "--group", "g-23", "--json"], b""),
        gamma_before
    );
    assert_eq!(
        home.ok(&["unit", "show", "alpha", "--group", "g-23", "--json"], b""),
        alpha_before
    );
    let beta_s1 = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1["active"], false);
    assert_eq!(beta_s1["parent"], "beta");
    let gamma_s1 = home.ok(
        &["unit", "show", "gamma-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(gamma_s1["active"], true);
    assert_eq!(gamma_s1["parent"], "gamma");
    home.refused(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );
    home.refused(
        &["unit", "show", "zeta", "--group", "g-23", "--json"],
        b"",
        "unknown_unit",
    );

    // 4. Adding `epsilon` with a distinct commander seat still succeeds while keeping the retained
    // parents and children intact.
    let distinct_seat = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            { "id": "hq", "kind": "battalion" },
            {
                "id": "alpha",
                "kind": "platoon",
                "parent": "hq",
                "repo": "alpha",
                "provider": "codex",
                "mode": "defend"
            },
            {
                "id": "epsilon",
                "kind": "platoon",
                "parent": "hq",
                "repo": "epsilon",
                "provider": "codex",
                "mode": "defend",
                "seat": "epsilon-lt"
            }
        ]
    }))
    .unwrap();
    let preview = home.ok(
        &["group", "apply", "g-23", "--revision", &rev, "--json"],
        &distinct_seat,
    );
    assert_eq!(preview["confirm_required"], true);
    let applied = home.ok(
        &[
            "group",
            "apply",
            "g-23",
            "--revision",
            &rev,
            "--confirm",
            "--json",
        ],
        &distinct_seat,
    );
    assert_eq!(applied["applied"], true);
    let epsilon = home.ok(
        &["unit", "show", "epsilon", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(epsilon["active"], true);
    assert_eq!(epsilon["commander"], "epsilon-lt");
    let beta_s1_after = home.ok(
        &["unit", "show", "beta-s1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(beta_s1_after["active"], false);
    assert_eq!(beta_s1_after["parent"], "beta");
}
