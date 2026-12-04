//! Check the bounded identifier rule at the public store contract boundary.

use formation_store::contract::bounded_identifier;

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
