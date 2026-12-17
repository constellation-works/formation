//! Unit tests for offline and roster-aware house catalog validation.

#![allow(
    clippy::expect_used,
    reason = "unit test fixtures expect setup and serialization to succeed"
)]

use cw_base::Error;
use formation_store::contract::{ProcedureEvidenceMode, ProcedurePhase, ProcedureScope};
use formation_store::{Role, RosterSeat, Store};
use serde_json::{Value, json};

use crate::Env;
use crate::app::grant::house::RuleEntry;
use crate::app::grant::{Outcome, binding, house, load};
use crate::app::roster;
use crate::composition::Caller;

fn bytes(document: &Value) -> Vec<u8> {
    serde_json::to_vec(document).expect("fixture serializes")
}

fn error_code<T>(result: Result<T, Error>) -> Option<String> {
    result.err().map(|error| error.code().to_owned())
}

fn loaded_validation(document: &Value, roster: &[RosterSeat]) -> Result<(), Error> {
    house::decode(&bytes(document))?
        .validate(roster)
        .map(|_| ())
}

fn v1_grant(target: &str) -> Value {
    json!({
        "version": 1,
        "grants": [{
            "effect": "withhold",
            "to": target,
            "class": "direction",
            "source": "unit test"
        }]
    })
}

fn v2_grant(target: &str) -> Value {
    json!({
        "version": 2,
        "grants": [{
            "effect": "withhold",
            "to": target,
            "class": "direction",
            "source": "unit test"
        }]
    })
}

fn v2_rule(target: &str) -> Value {
    json!({
        "version": 2,
        "subjects": [{"name": "drain", "covers": "Drain operations"}],
        "rules": [{
            "id": "drain-rule",
            "to": [target],
            "about": ["drain"],
            "rule": "Start drains.",
            "source": "unit test"
        }]
    })
}

fn site_capt_roster() -> Vec<RosterSeat> {
    vec![RosterSeat {
        name: "site-capt".to_owned(),
        role: "captain".to_owned(),
        workspace: Some("site".to_owned()),
        workspaces: vec!["site".to_owned()],
        model: None,
        effort: None,
        record: None,
        reports_to: None,
    }]
}

#[test]
fn admiral_is_refused_for_offline_and_roster_aware_house_targets() {
    for (document, expected) in [
        (v1_grant("admiral"), "unknown_holder"),
        (v2_grant("admiral"), "unknown_holder"),
        (v2_rule("admiral"), "unknown_rank"),
    ] {
        assert_eq!(
            error_code(house::check(&bytes(&document)).map(|_| ())).as_deref(),
            Some(expected),
            "offline validation: {document}"
        );
        assert_eq!(
            error_code(loaded_validation(&document, &[])).as_deref(),
            Some(expected),
            "roster-aware validation: {document}"
        );
    }
}

#[test]
fn site_capt_remains_valid_offline_and_with_an_applied_roster() {
    let roster = site_capt_roster();
    for document in [
        v1_grant("site-capt"),
        v2_grant("site-capt"),
        v2_rule("site-capt"),
    ] {
        assert!(
            house::check(&bytes(&document)).is_ok(),
            "offline: {document}"
        );
        assert!(
            loaded_validation(&document, &roster).is_ok(),
            "roster-aware: {document}"
        );
    }
}

#[test]
fn v3_catalog_accepts_json_and_toml_with_procedures_and_empty_omitted_sections() {
    let json_doc = json!({
        "version": 3,
        "procedure_steps": [
            {
                "id": "inspect-workspace",
                "instructions": "Inspect the assigned workspace.",
                "evidence": "independent_reader",
                "reader": "workspace-health"
            },
            {
                "id": "handoff",
                "instructions": "Record the remaining work.",
                "evidence": "self_report"
            },
            {
                "id": "peer-signoff",
                "instructions": "Confirm close evidence independently.",
                "evidence": "peer_review"
            }
        ],
        "procedures": [
            {
                "role": "captain",
                "phase": "start",
                "scope": "assigned_workspaces",
                "steps": ["inspect-workspace"]
            },
            {
                "role": "chief",
                "phase": "close",
                "scope": "seat",
                "steps": ["handoff", "peer-signoff"]
            },
            {
                "role": "captain",
                "phase": "start",
                "scope": "seat",
                "steps": ["handoff"]
            }
        ]
    });
    let checked = house::check(&bytes(&json_doc)).expect("valid v3 JSON");
    assert_eq!(checked.version, 3);
    assert_eq!(checked.procedure_steps, 3);
    assert_eq!(checked.procedures, 3);

    let toml_doc = r#"
version = 3

[[procedure_steps]]
id = "inspect-workspace"
instructions = "Inspect the assigned workspace."
evidence = "independent_reader"
reader = "workspace-health"

[[procedure_steps]]
id = "handoff"
instructions = "Record the remaining work."
evidence = "self_report"

[[procedures]]
role = "captain"
phase = "start"
scope = "assigned_workspaces"
steps = ["inspect-workspace"]

[[procedures]]
role = "chief"
phase = "close"
scope = "seat"
steps = ["handoff"]
"#;
    let checked_toml = house::check(toml_doc.as_bytes()).expect("valid v3 TOML");
    assert_eq!(checked_toml.version, 3);
    assert_eq!(checked_toml.procedure_steps, 2);
    assert_eq!(checked_toml.procedures, 2);

    let empty_v3 = house::check(br#"{"version": 3}"#).expect("empty v3 valid");
    assert_eq!(empty_v3.version, 3);
    assert_eq!(empty_v3.procedure_steps, 0);
    assert_eq!(empty_v3.procedures, 0);
}

#[test]
fn v3_validation_rejects_unknown_fields_command_fields_bad_roles_dups_and_unknown_refs() {
    let cases: Vec<(Value, &str)> = vec![
        // Unknown and arbitrary command/script execution fields on top-level, step and procedure.
        (
            json!({"version": 3, "command": "echo nope"}),
            "invalid_grants_file",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "s1", "instructions": "Check.", "evidence": "self_report",
                    "command": "rm -rf /"
                }]
            }),
            "invalid_grants_file",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "s1", "instructions": "Check.", "evidence": "self_report",
                    "script": "echo hi"
                }]
            }),
            "invalid_grants_file",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "s1", "instructions": "Check.", "evidence": "self_report"
                }],
                "procedures": [{
                    "role": "chief", "phase": "start", "scope": "seat",
                    "steps": ["s1"], "exec": "sh"
                }]
            }),
            "invalid_grants_file",
        ),
        // Invalid step id, duplicate step id, empty instructions, bad evidence, bad reader.
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "bad id!", "instructions": "Check.", "evidence": "self_report"
                }]
            }),
            "invalid_procedure_step",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "dup", "instructions": "One.", "evidence": "self_report"},
                    {"id": "dup", "instructions": "Two.", "evidence": "self_report"}
                ]
            }),
            "procedure_step_exists",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "empty-inst", "instructions": "   ", "evidence": "self_report"
                }]
            }),
            "invalid_procedure_step",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "bad-ev", "instructions": "Check.", "evidence": "magic"
                }]
            }),
            "invalid_procedure_step",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "no-reader", "instructions": "Check.", "evidence": "independent_reader"
                }]
            }),
            "invalid_procedure_step",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "shell-reader", "instructions": "Check.",
                    "evidence": "independent_reader", "reader": "sh -c id"
                }]
            }),
            "invalid_procedure_step",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "unexpected-reader", "instructions": "Check.",
                    "evidence": "self_report", "reader": "workspace-health"
                }]
            }),
            "invalid_procedure_step",
        ),
        // Invalid role (including admiral), phase, scope, empty steps, unknown ref, duplicates.
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "admiral", "phase": "start", "scope": "seat", "steps": ["s1"]}
                ]
            }),
            "invalid_procedure",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "boss", "phase": "start", "scope": "seat", "steps": ["s1"]}
                ]
            }),
            "invalid_procedure",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "chief", "phase": "middle", "scope": "seat", "steps": ["s1"]}
                ]
            }),
            "invalid_procedure",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "chief", "phase": "start", "scope": "room", "steps": ["s1"]}
                ]
            }),
            "invalid_procedure",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "chief", "phase": "start", "scope": "seat", "steps": []}
                ]
            }),
            "invalid_procedure",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "chief", "phase": "start", "scope": "seat", "steps": ["missing"]}
                ]
            }),
            "unknown_procedure_step",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "chief", "phase": "start", "scope": "seat", "steps": ["s1", "s1"]}
                ]
            }),
            "duplicate_procedure_obligation",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [
                    {"id": "s1", "instructions": "Check.", "evidence": "self_report"}
                ],
                "procedures": [
                    {"role": "chief", "phase": "start", "scope": "seat", "steps": ["s1"]},
                    {"role": "chief", "phase": "start", "scope": "seat", "steps": ["s1"]}
                ]
            }),
            "duplicate_procedure_obligation",
        ),
    ];
    let roster = site_capt_roster();
    for (document, expected) in cases {
        assert_eq!(
            error_code(house::check(&bytes(&document))).as_deref(),
            Some(expected),
            "offline: {document}"
        );
        assert_eq!(
            error_code(loaded_validation(&document, &roster)).as_deref(),
            Some(expected),
            "roster-aware: {document}"
        );
    }

    // TOML command execution field is also refused.
    let toml_cmd = concat!(
        "version = 3\n",
        "[[procedure_steps]]\n",
        "id = \"s1\"\n",
        "instructions = \"Check.\"\n",
        "evidence = \"self_report\"\n",
        "command = \"id\"\n",
    );
    assert_eq!(
        error_code(house::check(toml_cmd.as_bytes())).as_deref(),
        Some("invalid_grants_file")
    );
}

#[test]
fn v3_house_load_is_atomic_idempotent_and_rolls_back_on_error() {
    let root = cw_testkit::TempRoot::new("FORMATION").expect("temp root");
    let room_dir = root.path().join("rooms").join("shift");
    let store = Store::create(&room_dir).expect("create room");
    let applied_roster = formation_store::decode(
        br#"{
            "version": 3,
            "seats": [
                {"name": "0-chief", "role": "chief", "host": "headless"},
                {"name": "paired-capt", "role": "captain", "host": "headless",
                 "workspace": "orbit", "workspaces": ["scribe"]}
            ],
            "routes": []
        }"#,
    )
    .expect("decode roster");
    store
        .write(|tx| {
            tx.seats().bind("0-chief", None)?;
            tx.roster().apply(&applied_roster, 100, Some("0-chief"))
        })
        .expect("seed room");

    let caller = Caller::Explicit("0-chief".to_owned());

    let catalog_a = json!({
        "version": 3,
        "grants": [{
            "effect": "withhold",
            "to": "chief",
            "class": "direction",
            "source": "unit test"
        }],
        "procedure_steps": [{
            "id": "inspect-workspace",
            "instructions": "Inspect assigned workspace.",
            "evidence": "independent_reader",
            "reader": "workspace-health"
        }],
        "procedures": [{
            "role": "captain",
            "phase": "start",
            "scope": "assigned_workspaces",
            "steps": ["inspect-workspace"]
        }]
    });

    let (first, _) = load::load(&store, &caller, 110, 0, &bytes(&catalog_a), "house load")
        .expect("first v3 load");
    let Outcome::Loaded(first_loaded) = first else {
        panic!("expected Loaded outcome");
    };
    assert_eq!(first_loaded.version, 3);
    assert_eq!(first_loaded.procedure_steps, 1);
    assert_eq!(first_loaded.procedures, 1);
    assert!(!first_loaded.unchanged);

    // Reloading the exact same catalog is a no-op and does not advance catalog_revision.
    let (second, _) = load::load(&store, &caller, 120, 0, &bytes(&catalog_a), "house load")
        .expect("second identical v3 load");
    let Outcome::Loaded(second_loaded) = second else {
        panic!("expected Loaded outcome");
    };
    assert!(second_loaded.unchanged);
    assert_eq!(
        store
            .read()
            .expect("read")
            .procedures()
            .latest_catalog()
            .expect("latest")
            .map(|cat| cat.revision),
        Some(1)
    );

    // Invalid v3 catalog (valid procedure + unknown grant seat) rolls back atomically.
    let invalid = json!({
        "version": 3,
        "grants": [{
            "effect": "withhold",
            "to": "missing-seat",
            "class": "direction",
            "source": "unit test"
        }],
        "procedure_steps": [{
            "id": "other",
            "instructions": "Other.",
            "evidence": "self_report"
        }],
        "procedures": [{
            "role": "chief",
            "phase": "close",
            "scope": "seat",
            "steps": ["other"]
        }]
    });
    let rejected = load::load(&store, &caller, 130, 0, &bytes(&invalid), "house load");
    assert_eq!(error_code(rejected).as_deref(), Some("unknown_holder"));

    // Prior grants and procedures remain completely untouched.
    let snap = store.read().expect("read after rollback");
    let steps = snap.procedures().active_steps().expect("active steps");
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].id, "inspect-workspace");
    assert_eq!(steps[0].evidence, ProcedureEvidenceMode::IndependentReader);
    let bindings = snap
        .procedures()
        .active_bindings()
        .expect("active bindings");
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].role, Role::Captain);
    assert_eq!(bindings[0].phase, ProcedurePhase::Start);
    assert_eq!(bindings[0].scope, ProcedureScope::AssignedWorkspaces);
    assert_eq!(snap.grants().active().expect("active grants").len(), 1);
}

#[test]
fn roster_check_validates_multi_workspace_bindings() {
    let env = Env::default();

    let valid = json!({
        "version": 3,
        "seats": [
            {"name": "0-chief", "role": "chief", "host": "headless"},
            {"name": "paired-capt", "role": "captain", "host": "headless",
             "workspace": "orbit", "workspaces": ["scribe"]},
            {"name": "list-capt", "role": "captain", "host": "headless",
             "workspaces": ["docs", "site"]}
        ],
        "routes": []
    });
    let ok = roster::exec(&env, roster::Command::Check(bytes(&valid)), |res| res);
    assert!(ok.is_ok(), "paired and list captains should pass");

    let empty_list = json!({
        "version": 3,
        "seats": [
            {"name": "paired-capt", "role": "captain", "host": "headless",
             "workspace": "orbit", "workspaces": []}
        ],
        "routes": []
    });
    let empty_err = roster::exec(&env, roster::Command::Check(bytes(&empty_list)), |res| res);
    assert_eq!(error_code(empty_err).as_deref(), Some("invalid_roster"));

    let bad_name = json!({
        "version": 3,
        "seats": [
            {"name": "paired-capt", "role": "captain", "host": "headless",
             "workspace": "orbit", "workspaces": ["bad workspace!"]}
        ],
        "routes": []
    });
    let bad_err = roster::exec(&env, roster::Command::Check(bytes(&bad_name)), |res| res);
    assert_eq!(error_code(bad_err).as_deref(), Some("invalid_roster"));

    let duplicate_captain = json!({
        "version": 3,
        "seats": [
            {"name": "capt-a", "role": "captain", "host": "headless",
             "workspace": "orbit", "workspaces": ["scribe"]},
            {"name": "capt-b", "role": "captain", "host": "headless",
             "workspace": "scribe"}
        ],
        "routes": []
    });
    let dup_err = roster::exec(
        &env,
        roster::Command::Check(bytes(&duplicate_captain)),
        |res| res,
    );
    assert_eq!(error_code(dup_err).as_deref(), Some("invalid_roster"));
}

#[test]
fn unstaffed_workspaces_counts_every_assigned_workspace_as_staffed() {
    let seat = |name: &str, workspace: Option<&str>, workspaces: &[&str]| RosterSeat {
        name: name.to_owned(),
        role: "captain".to_owned(),
        workspace: workspace.map(str::to_owned),
        workspaces: workspaces.iter().map(|ws| (*ws).to_owned()).collect(),
        model: None,
        effort: None,
        record: None,
        reports_to: None,
    };
    let roster = vec![
        seat("paired-capt", Some("orbit"), &["scribe"]),
        seat("list-capt", None, &["docs", "site"]),
    ];
    let rule = |workspaces: &[&str]| RuleEntry {
        id: "rule".to_owned(),
        rule: "Rule.".to_owned(),
        to: vec!["captain".to_owned()],
        workspaces: workspaces.iter().map(|ws| (*ws).to_owned()).collect(),
        about: Vec::new(),
        source: "unit test".to_owned(),
        supersedes: Vec::new(),
        instead_of: Vec::new(),
        beside: Vec::new(),
        enforced_by: None,
    };
    let staffed = rule(&["orbit", "scribe", "docs", "site", "all"]);
    assert!(binding::unstaffed_workspaces(&roster, &[staffed]).is_empty());
    let mixed = rule(&["scribe", "archived", "site"]);
    assert_eq!(
        binding::unstaffed_workspaces(&roster, &[mixed]),
        ["archived"]
    );
}
