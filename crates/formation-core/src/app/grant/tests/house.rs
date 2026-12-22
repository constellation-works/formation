//! Unit tests for offline and roster-aware house catalog validation.

#![allow(
    clippy::expect_used,
    reason = "unit test fixtures expect setup and serialization to succeed"
)]

use cw_base::Error;
use formation_store::{HomeStore, RosterSeat};
use serde_json::{Value, json};

use crate::app::grant::house::RuleEntry;
use crate::app::grant::{Outcome, binding, house, load};
use crate::composition::Caller;
use crate::composition::open_group;

fn bytes(document: &Value) -> Vec<u8> {
    serde_json::to_vec(document).expect("fixture serializes")
}

fn error_code<T>(result: Result<T, Error>) -> Option<String> {
    result.err().map(|error| error.code().to_owned())
}

fn loaded_validation(document: &Value, roster: &[RosterSeat]) -> Result<(), Error> {
    house::decode(&bytes(document))?
        .validate(Some(roster))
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

fn site_lt_roster() -> Vec<RosterSeat> {
    vec![RosterSeat {
        name: "site-lt".to_owned(),
        role: "lieutenant".to_owned(),
        workspace: Some("site".to_owned()),
        workspaces: vec!["site".to_owned()],
        model: None,
        effort: None,
        record: None,
        reports_to: None,
    }]
}

#[test]
fn the_operator_is_refused_for_offline_and_roster_aware_house_targets() {
    for (document, expected) in [
        (v1_grant("admiral"), "unknown_holder"),
        (v2_grant("general"), "unknown_holder"),
        (v2_rule("admiral"), "unknown_rank"),
        (v2_rule("general"), "unknown_rank"),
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
fn site_lt_remains_valid_offline_and_with_an_applied_roster() {
    let roster = site_lt_roster();
    for document in [v1_grant("site-lt"), v2_grant("site-lt"), v2_rule("site-lt")] {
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
fn v3_catalog_reads_as_v2_and_refuses_removed_procedure_sections() {
    let empty_v3 = house::check(br#"{"version": 3}"#).expect("empty v3 valid");
    assert_eq!(empty_v3.version, 3);

    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"version": 3, "command": "echo nope"}),
            "invalid_grants_file",
        ),
        (
            json!({
                "version": 3,
                "procedure_steps": [{
                    "id": "s1", "instructions": "Check.", "evidence": "self_report"
                }]
            }),
            "invalid_grants_file",
        ),
        (
            json!({
                "version": 3,
                "procedures": [{
                    "role": "colonel", "phase": "start", "scope": "seat", "steps": ["s1"]
                }]
            }),
            "invalid_grants_file",
        ),
    ];
    let roster = site_lt_roster();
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

    let toml_steps = concat!(
        "version = 3\n",
        "[[procedure_steps]]\n",
        "id = \"s1\"\n",
        "instructions = \"Check.\"\n",
        "evidence = \"self_report\"\n",
    );
    assert_eq!(
        error_code(house::check(toml_steps.as_bytes())).as_deref(),
        Some("invalid_grants_file")
    );
}

#[test]
fn v3_house_load_is_atomic_idempotent_and_rolls_back_on_error() {
    let root = cw_testkit::TempRoot::new("FORMATION").expect("temp root");
    let group = open_group(root.path(), "g-1");
    let store = HomeStore::open(root.path()).expect("open home");
    let seat = |name: &str, role: &str| RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: None,
        workspaces: Vec::new(),
        reports_to: None,
        model: None,
        effort: None,
        record: None,
    };
    store
        .write_group(&group, |tx| {
            let _ = tx.seats().bind("0-colonel", None)?;
            let seats = [seat("0-colonel", "colonel"), seat("orbit-lt", "lieutenant")];
            tx.roster().replace_seats(&seats)?;
            tx.roster().stamp(100, Some("0-colonel"))
        })
        .expect("seed group");
    let caller = Caller::Explicit("0-colonel".to_owned());
    let load = |now, catalog: &Value| {
        load::load_group(
            &store,
            &group,
            &caller,
            now,
            0,
            &bytes(catalog),
            "house load",
        )
    };

    let catalog_a = json!({
        "version": 3,
        "grants": [{
            "effect": "withhold",
            "to": "colonel",
            "class": "direction",
            "source": "unit test"
        }]
    });

    let (first, _) = load(110, &catalog_a).expect("first v3 load");
    let Outcome::Loaded(first_loaded) = first else {
        panic!("expected Loaded outcome");
    };
    assert_eq!(first_loaded.version, 3);
    assert_eq!(first_loaded.grants, 1);
    assert!(!first_loaded.unchanged);

    // Reloading the exact same catalog is a no-op.
    let (second, _) = load(120, &catalog_a).expect("second identical v3 load");
    let Outcome::Loaded(second_loaded) = second else {
        panic!("expected Loaded outcome");
    };
    assert!(second_loaded.unchanged);

    // An invalid v3 catalog (unknown grant seat) rolls back atomically.
    let invalid = json!({
        "version": 3,
        "grants": [{
            "effect": "withhold",
            "to": "missing-seat",
            "class": "direction",
            "source": "unit test"
        }]
    });
    let rejected = load(130, &invalid);
    assert_eq!(error_code(rejected).as_deref(), Some("unknown_holder"));

    // The prior standing withhold remains untouched.
    let snapshot = store.read().expect("read after rollback");
    let snap = snapshot.group(&group).expect("group");
    assert_eq!(snap.grants().active().expect("active grants").len(), 1);
}

#[test]
fn unstaffed_workspaces_counts_every_assigned_workspace_as_staffed() {
    let seat = |name: &str, workspace: Option<&str>, workspaces: &[&str]| RosterSeat {
        name: name.to_owned(),
        role: "lieutenant".to_owned(),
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
        to: vec!["lieutenant".to_owned()],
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
