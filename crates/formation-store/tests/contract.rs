//! Check public store contracts, group idempotency, conflict refusal and revision safety.

use formation_store::contract::{
    GROUP_FORMAT_VERSION, GroupChangeKind, GroupCloseKind, GroupId, GroupIdOrigin,
    GroupLifecycleState, HOME_DB_FILENAME, HOME_FORMAT_VERSION, LEGACY_ROOM_FORMAT_VERSION,
    OpeningAttempt, bounded_identifier, group_id, opening_attempt,
};

#[test]
fn bounded_identifier_accepts_names_up_to_96_bytes() {
    assert!(bounded_identifier(&"a".repeat(96)));
    assert!(bounded_identifier("seat_1-x"));
}

#[test]
fn bounded_identifier_rejects_overlong_empty_and_punctuated_names() {
    assert!(!bounded_identifier(&"a".repeat(97)));
    assert!(!bounded_identifier(""));
    assert!(!bounded_identifier("a.b"));
}

#[test]
fn group_contract_validators_and_wire_names_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(LEGACY_ROOM_FORMAT_VERSION, 1);
    assert_eq!(GROUP_FORMAT_VERSION, 2);
    assert_eq!(HOME_DB_FILENAME, "formation.sqlite3");
    assert_eq!(HOME_FORMAT_VERSION, 1);

    assert!(group_id("g-23"));
    assert!(group_id(&"g".repeat(96)));
    assert!(!group_id(""));
    assert!(!group_id(&"g".repeat(97)));
    assert!(!group_id("../escape"));

    assert!(opening_attempt("open_2026-12-20_01"));
    assert!(opening_attempt(&"a".repeat(128)));
    assert!(!opening_attempt(""));
    assert!(!opening_attempt(&"a".repeat(129)));
    assert!(!opening_attempt("open.1"));

    let id = GroupId::try_new("g-23")?;
    assert_eq!(id.as_str(), "g-23");
    assert_eq!(serde_json::to_string(&id)?, r#""g-23""#);
    assert_eq!(serde_json::from_str::<GroupId>(r#""g-23""#)?, id);
    assert!(serde_json::from_str::<GroupId>(r#""bad/id""#).is_err());

    let attempt = OpeningAttempt::try_new("attempt-1")?;
    assert_eq!(attempt.as_str(), "attempt-1");
    assert_eq!(serde_json::to_string(&attempt)?, r#""attempt-1""#);
    assert_eq!(
        serde_json::from_str::<OpeningAttempt>(r#""attempt-1""#)?,
        attempt
    );
    assert!(serde_json::from_str::<OpeningAttempt>(r#""""#).is_err());

    for origin in [GroupIdOrigin::Scribe, GroupIdOrigin::Local] {
        assert_eq!(GroupIdOrigin::from_wire(origin.as_str()), Some(origin));
    }
    assert_eq!(GroupIdOrigin::from_wire("unknown"), None);

    for state in [
        GroupLifecycleState::Active,
        GroupLifecycleState::Suspended,
        GroupLifecycleState::Closed,
    ] {
        assert_eq!(GroupLifecycleState::from_wire(state.as_str()), Some(state));
    }
    assert_eq!(GroupLifecycleState::from_wire("archived"), None);

    for kind in [GroupCloseKind::Verified, GroupCloseKind::Incomplete] {
        assert_eq!(GroupCloseKind::from_wire(kind.as_str()), Some(kind));
    }
    assert_eq!(GroupCloseKind::from_wire("forced"), None);

    for kind in [
        GroupChangeKind::Open,
        GroupChangeKind::Update,
        GroupChangeKind::Apply,
        GroupChangeKind::Suspend,
        GroupChangeKind::Resume,
        GroupChangeKind::Close,
    ] {
        assert_eq!(GroupChangeKind::from_wire(kind.as_str()), Some(kind));
    }
    assert_eq!(GroupChangeKind::from_wire("delete"), None);
    Ok(())
}
