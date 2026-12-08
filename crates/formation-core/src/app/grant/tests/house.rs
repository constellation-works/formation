//! Unit tests for offline and roster-aware house catalog validation.

#![allow(
    clippy::expect_used,
    reason = "unit test fixtures expect JSON serialization to succeed"
)]

use cw_base::Error;
use formation_store::RosterSeat;
use serde_json::{Value, json};

use crate::app::grant::house;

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
            "effect": "grant",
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
            "effect": "grant",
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
