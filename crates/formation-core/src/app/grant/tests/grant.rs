//! Unit tests for the class catalog, precedence rules and self-entered detection.
#![allow(
    clippy::unwrap_used,
    reason = "unit tests panic on unexpected setup errors"
)]

use formation_store::RosterSeat;
use formation_store::contract::{
    AuditInput, GrantEffect, GrantLifetime, GrantOrigin, GrantRecord, GrantTargetKind,
};

use crate::app::grant::ListQuery;
use crate::app::grant::catalog::{self, CATALOG, DefaultHolder};
use crate::app::grant::house;
use crate::app::grant::rule::{effective_for_seat, evaluate_one, is_self_entered};

struct GrantSpec<'a> {
    id: i64,
    effect: GrantEffect,
    target_kind: GrantTargetKind,
    target: &'a str,
    class: &'a str,
    workspace: &'a str,
    origin: GrantOrigin,
    entered_by: Option<&'a str>,
    entered_at: i64,
    entered_at_ns: i64,
}

fn seat(name: &str, role: &str, workspace: Option<&str>, reports_to: Option<&str>) -> RosterSeat {
    RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: workspace.map(str::to_owned),
        model: None,
        effort: None,
        record: None,
        reports_to: reports_to.map(str::to_owned),
    }
}

fn make_grant(spec: GrantSpec<'_>) -> GrantRecord {
    GrantRecord {
        id: spec.id,
        effect: spec.effect,
        target_kind: spec.target_kind,
        target: spec.target.to_owned(),
        class: spec.class.to_owned(),
        workspace: spec.workspace.to_owned(),
        limit: None,
        lifetime: GrantLifetime::Day,
        origin: spec.origin,
        source: "test source".to_owned(),
        entered_by: spec.entered_by.map(str::to_owned),
        entered_at: spec.entered_at,
        entered_at_ns: spec.entered_at_ns,
        revoked_at: None,
        revoked_by: None,
    }
}

#[test]
fn catalog_matches_scope_and_marks_ungrantable_classes() {
    let names: Vec<&str> = CATALOG.iter().map(|spec| spec.name).collect();
    assert_eq!(
        names,
        [
            "repair",
            "ship",
            "land",
            "staffing",
            "design",
            "breaking",
            "direction",
            "release",
            "operator",
            "override",
            "credentials",
            "grant",
        ]
    );
    for spec in CATALOG {
        let expected_grantable = !matches!(spec.name, "grant" | "credentials");
        assert_eq!(spec.grantable, expected_grantable, "{}", spec.name);
    }
}

#[test]
fn repair_default_moves_to_sergeant_only_where_staffed() {
    let roster = vec![
        seat("0-chief", "chief", None, None),
        seat("orbit-capt", "captain", Some("orbit"), Some("0-chief")),
        seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-capt")),
        seat("site-capt", "captain", Some("site"), Some("0-chief")),
    ];

    let orbit_capt = effective_for_seat(&roster[1], &roster, &[], CATALOG);
    let orbit_sgt = effective_for_seat(&roster[2], &roster, &[], CATALOG);
    let site_capt = effective_for_seat(&roster[3], &roster, &[], CATALOG);

    fn classes(eff: &crate::app::grant::EffectiveSeat) -> Vec<&str> {
        eff.settles
            .iter()
            .map(|entry| entry.class.as_str())
            .collect()
    }
    assert_eq!(classes(&orbit_capt), ["ship", "land"]);
    assert_eq!(classes(&orbit_sgt), ["repair"]);
    assert_eq!(classes(&site_capt), ["repair", "ship", "land"]);
}

#[test]
fn precedence_follows_seat_workspace_layer_time_and_withhold_tie() {
    let roster = vec![
        seat("0-chief", "chief", None, None),
        seat("site-capt", "captain", Some("site"), Some("0-chief")),
    ];
    let site_capt = &roster[1];

    // 1. Room over house file over catalog.
    let house_withhold = make_grant(GrantSpec {
        id: 1,
        effect: GrantEffect::Withhold,
        target_kind: GrantTargetKind::Rank,
        target: "captain",
        class: "land",
        workspace: "all",
        origin: GrantOrigin::HouseFile,
        entered_by: None,
        entered_at: 50,
        entered_at_ns: 0,
    });
    let room_grant = make_grant(GrantSpec {
        id: 2,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "captain",
        class: "land",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 40,
        entered_at_ns: 0,
    });
    let winner = evaluate_one(
        site_capt,
        "land",
        "site",
        &roster,
        std::slice::from_ref(&house_withhold),
        CATALOG,
    )
    .unwrap();
    assert_eq!(winner.effect, GrantEffect::Withhold);
    let winner = evaluate_one(
        site_capt,
        "land",
        "site",
        &roster,
        &[house_withhold, room_grant],
        CATALOG,
    )
    .unwrap();
    assert_eq!(winner.effect, GrantEffect::Grant);

    // 2. Specific workspace over `all`.
    let rank_all_grant = make_grant(GrantSpec {
        id: 1,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "captain",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 200,
        entered_at_ns: 0,
    });
    let rank_site_withhold = make_grant(GrantSpec {
        id: 2,
        effect: GrantEffect::Withhold,
        target_kind: GrantTargetKind::Rank,
        target: "captain",
        class: "direction",
        workspace: "site",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 100,
        entered_at_ns: 0,
    });
    let winner = evaluate_one(
        site_capt,
        "direction",
        "site",
        &roster,
        &[rank_all_grant.clone(), rank_site_withhold.clone()],
        CATALOG,
    )
    .unwrap();
    assert_eq!(winner.effect, GrantEffect::Withhold);

    // 3. Seat over rank (even when rank is workspace-specific and seat is `all`).
    let seat_all_grant = make_grant(GrantSpec {
        id: 3,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Seat,
        target: "site-capt",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 50,
        entered_at_ns: 0,
    });
    let winner = evaluate_one(
        site_capt,
        "direction",
        "site",
        &roster,
        &[rank_site_withhold, seat_all_grant],
        CATALOG,
    )
    .unwrap();
    assert_eq!(winner.effect, GrantEffect::Grant);
    assert_eq!(winner.grant_id, Some(3));

    // 4. Later over earlier when equal on seat/workspace/layer.
    let earlier_withhold = make_grant(GrantSpec {
        id: 1,
        effect: GrantEffect::Withhold,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 100,
        entered_at_ns: 10,
    });
    let later_grant = make_grant(GrantSpec {
        id: 2,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 100,
        entered_at_ns: 20,
    });
    let winner = evaluate_one(
        &roster[0],
        "direction",
        "all",
        &roster,
        &[earlier_withhold, later_grant],
        CATALOG,
    )
    .unwrap();
    assert_eq!(winner.effect, GrantEffect::Grant);

    // 5. Withhold over grant entered at the exact same time, regardless of id order.
    let same_time_withhold = make_grant(GrantSpec {
        id: 1,
        effect: GrantEffect::Withhold,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 100,
        entered_at_ns: 500,
    });
    let same_time_grant = make_grant(GrantSpec {
        id: 2,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 100,
        entered_at_ns: 500,
    });
    let winner = evaluate_one(
        &roster[0],
        "direction",
        "all",
        &roster,
        &[same_time_withhold, same_time_grant],
        CATALOG,
    )
    .unwrap();
    assert_eq!(winner.effect, GrantEffect::Withhold);
    assert_eq!(winner.grant_id, Some(1));
}

#[test]
fn a_chief_grant_for_all_covers_every_workspace_whatever_its_roster_workspace() {
    let roster = vec![
        seat("0-chief", "chief", Some("hq"), None),
        seat("site-capt", "captain", Some("site"), Some("0-chief")),
        seat("orbit-capt", "captain", Some("orbit"), Some("0-chief")),
    ];
    let grant_all = |target: &'static str| {
        make_grant(GrantSpec {
            id: 1,
            effect: GrantEffect::Grant,
            target_kind: GrantTargetKind::Rank,
            target,
            class: "operator",
            workspace: "all",
            origin: GrantOrigin::HouseFile,
            entered_by: None,
            entered_at: 10,
            entered_at_ns: 0,
        })
    };
    let chief_row = grant_all("chief");
    let grants = std::slice::from_ref(&chief_row);

    // The chief settles a unit workspace's request, and the list says `all`.
    for workspace in ["site", "orbit", "hq", "all"] {
        let winner =
            evaluate_one(&roster[0], "operator", workspace, &roster, grants, CATALOG).unwrap();
        assert_eq!(winner.effect, GrantEffect::Grant, "{workspace}");
        assert_eq!(winner.grant_id, Some(1), "{workspace}");
    }
    let listed = effective_for_seat(&roster[0], &roster, grants, CATALOG);
    let operator: Vec<_> = listed
        .settles
        .iter()
        .filter(|entry| entry.class == "operator")
        .map(|entry| entry.workspace.as_str())
        .collect();
    assert_eq!(operator, ["all"]);

    // A grant aimed at the chief seat itself for `all` reads the same way.
    let seat_row = make_grant(GrantSpec {
        id: 2,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Seat,
        target: "0-chief",
        class: "operator",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 20,
        entered_at_ns: 0,
    });
    let grants = std::slice::from_ref(&seat_row);
    for workspace in ["site", "orbit", "hq"] {
        let winner =
            evaluate_one(&roster[0], "operator", workspace, &roster, grants, CATALOG).unwrap();
        assert_eq!(winner.grant_id, Some(2), "{workspace}");
    }
    let listed = effective_for_seat(&roster[0], &roster, grants, CATALOG);
    let operator: Vec<_> = listed
        .settles
        .iter()
        .filter(|entry| entry.class == "operator")
        .map(|entry| entry.workspace.as_str())
        .collect();
    assert_eq!(operator, ["all"]);

    // A captain's `all` row still stops at its own workspace.
    let captain_row = grant_all("captain");
    let grants = std::slice::from_ref(&captain_row);
    assert!(evaluate_one(&roster[1], "operator", "site", &roster, grants, CATALOG).is_some());
    assert!(evaluate_one(&roster[1], "operator", "orbit", &roster, grants, CATALOG).is_none());
}

#[test]
fn self_entered_matches_caller_seat_or_rank() {
    let roster = vec![
        seat("0-chief", "chief", None, None),
        seat("site-capt", "captain", Some("site"), Some("0-chief")),
    ];

    let rank_self = make_grant(GrantSpec {
        id: 1,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: Some("0-chief"),
        entered_at: 100,
        entered_at_ns: 0,
    });
    assert!(is_self_entered(&rank_self, &roster));

    let seat_self = make_grant(GrantSpec {
        id: 2,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Seat,
        target: "site-capt",
        class: "direction",
        workspace: "site",
        origin: GrantOrigin::Room,
        entered_by: Some("site-capt"),
        entered_at: 100,
        entered_at_ns: 0,
    });
    assert!(is_self_entered(&seat_self, &roster));

    let entered_for_other = make_grant(GrantSpec {
        id: 3,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "captain",
        class: "direction",
        workspace: "site",
        origin: GrantOrigin::Room,
        entered_by: Some("0-chief"),
        entered_at: 100,
        entered_at_ns: 0,
    });
    assert!(!is_self_entered(&entered_for_other, &roster));

    let outside_session = make_grant(GrantSpec {
        id: 4,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: None,
        entered_at: 100,
        entered_at_ns: 0,
    });
    assert!(!is_self_entered(&outside_session, &roster));

    let admiral_entered = make_grant(GrantSpec {
        id: 5,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::Room,
        entered_by: Some("admiral"),
        entered_at: 100,
        entered_at_ns: 0,
    });
    assert!(!is_self_entered(&admiral_entered, &roster));
}

#[test]
fn audit_metadata_redacts_grant_inputs_and_keeps_the_target_identifier() {
    use crate::app::grant::{Command, GrantApp, GrantView, Outcome};
    use crate::runtime::{App, AuditAction};

    let queue = |_: &str| false;
    let add_cmd = Command::Set {
        effect: GrantEffect::Grant,
        to: "chief".to_owned(),
        class: "direction".to_owned(),
        workspace: "all".to_owned(),
        limit: Some("secret limit words".to_owned()),
        lifetime: "day".to_owned(),
        source: Some("private admiral chat text".to_owned()),
        queue: &queue,
    };
    assert_eq!(
        GrantApp::audit(&add_cmd),
        Some(AuditAction::new(
            "grant add",
            [
                ("to", AuditInput::Redacted),
                ("class", AuditInput::Redacted),
                ("workspace", AuditInput::Redacted),
                ("limit", AuditInput::Redacted),
                ("lifetime", AuditInput::Redacted),
                ("source", AuditInput::Redacted),
            ],
        ))
    );

    let withhold_cmd = Command::Set {
        effect: GrantEffect::Withhold,
        to: "captain".to_owned(),
        class: "land".to_owned(),
        workspace: "site".to_owned(),
        limit: None,
        lifetime: "day".to_owned(),
        source: None,
        queue: &queue,
    };
    assert_eq!(
        GrantApp::audit(&withhold_cmd),
        Some(AuditAction::new(
            "grant withhold",
            [
                ("to", AuditInput::Redacted),
                ("class", AuditInput::Redacted),
                ("workspace", AuditInput::Redacted),
                ("limit", AuditInput::Absent),
                ("lifetime", AuditInput::Redacted),
                ("source", AuditInput::Absent),
            ],
        ))
    );

    let list_cmd = Command::List {
        query: ListQuery::default(),
    };
    assert_eq!(GrantApp::audit(&list_cmd), None);

    let check_cmd = Command::Check {
        seat: "0-chief".to_owned(),
        class: "direction".to_owned(),
        workspace: None,
    };
    assert_eq!(GrantApp::audit(&check_cmd), None);

    let recorded = Outcome::Recorded {
        grant: GrantView {
            id: 42,
            effect: GrantEffect::Grant,
            to: "chief".to_owned(),
            target_kind: GrantTargetKind::Rank,
            class: "direction".to_owned(),
            workspace: "all".to_owned(),
            limit: Some("secret limit words".to_owned()),
            lifetime: GrantLifetime::Day,
            source: "private admiral chat text".to_owned(),
            entered_by: None,
            entered_at: None,
            self_entered: false,
            origin: GrantOrigin::Room,
        },
        notified: Vec::new(),
    };
    let target = GrantApp::target(&recorded).unwrap();
    assert_eq!(target, "42");
    assert!(!target.contains("secret"));
    assert!(!target.contains("private"));
}

fn roster() -> Vec<RosterSeat> {
    vec![
        seat("0-chief", "chief", None, None),
        seat("site-capt", "captain", Some("site"), Some("0-chief")),
    ]
}

fn validated(document: &str) -> Result<house::HouseFile, &'static str> {
    house::decode(document.as_bytes())
        .and_then(|decoded| decoded.validate(&roster()))
        .map_err(|error| error.code())
}

#[test]
fn a_house_file_names_version_one_or_two_and_nothing_else() {
    for document in [
        r#"{"version":3}"#,
        r#"{"version":0}"#,
        r#"{"version":"1"}"#,
        "{}",
        r#"{"version":null}"#,
    ] {
        assert_eq!(validated(document).err(), Some("unknown_grants_version"));
    }
    for document in [
        "",
        "[]",
        r#"{"version":1,"extra":1}"#,
        r#"{"version":1,"rules":[]}"#,
        r#"{"version":1,"subjects":[]}"#,
        r#"{"version":2,"extra":1}"#,
        r#"{"version":1,"grants":[{}]}"#,
    ] {
        assert_eq!(validated(document).err(), Some("invalid_grants_file"));
    }
    assert!(validated(r#"{"version":1}"#).is_ok());
    assert!(validated(r#"{"version":2}"#).is_ok());
}

#[test]
fn a_house_file_adds_classes_and_never_removes_or_changes_one() {
    let grant = |class: &str| {
        format!(
            r#"{{"version":1,"grants":[{{"effect":"grant","to":"chief","class":"{class}","source":"chat"}}]}}"#
        )
    };
    assert_eq!(
        validated(&grant("grant")).err(),
        Some("class_not_grantable")
    );
    assert_eq!(
        validated(&grant("credentials")).err(),
        Some("class_not_grantable")
    );
    assert_eq!(validated(&grant("wording")).err(), Some("unknown_class"));
    assert_eq!(
        validated(r#"{"version":1,"remove_classes":["land"]}"#).err(),
        Some("class_not_removable")
    );
    assert_eq!(
        validated(r#"{"version":1,"classes":[{"name":"land","covers":"x"}]}"#).err(),
        Some("class_exists")
    );
    assert_eq!(
        validated(r#"{"version":1,"classes":[{"name":"w","covers":"x","holder":"boss"}]}"#).err(),
        Some("invalid_class")
    );

    let file = validated(
        r#"{"version":1,
            "classes":[{"name":"wording","covers":" a fix ","holder":"chief"}],
            "grants":[
              {"effect":"grant","to":"captain","class":"wording",
               "workspace":"site","source":"chat"},
              {"effect":"grant","to":"captain","class":"wording",
               "workspace":"site","source":"chat"},
              {"effect":"withhold","to":"site-capt","class":"land","source":"chat"}]}"#,
    )
    .unwrap();
    assert_eq!(file.classes.len(), 1);
    assert_eq!(file.classes[0].covers, "a fix");
    assert_eq!(file.entries.len(), 2);
    assert_eq!(file.entries[1].workspace, "all");
}

#[test]
fn house_classes_join_the_catalog_as_grantable_classes_with_their_own_holder() {
    let file = validated(
        r#"{"version":1,"classes":[{"name":"wording","covers":"a fix","holder":"chief"}]}"#,
    )
    .unwrap();
    let classes = catalog::with_house(&file.classes);
    assert_eq!(classes.len(), CATALOG.len() + 1);
    let added = classes.last().unwrap();
    assert_eq!(added.name, "wording");
    assert!(added.grantable);
    assert_eq!(
        added.default_holder.label(),
        DefaultHolder::from_wire("chief").unwrap().label()
    );

    let roster = roster();
    let chief = effective_for_seat(&roster[0], &roster, &[], &classes);
    assert!(chief.settles.iter().any(|entry| entry.class == "wording"));
    let without = effective_for_seat(&roster[0], &roster, &[], CATALOG);
    assert!(without.settles.iter().all(|entry| entry.class != "wording"));
}

#[test]
fn a_house_entry_is_never_self_entered() {
    let roster = roster();
    let entry = make_grant(GrantSpec {
        id: 1,
        effect: GrantEffect::Grant,
        target_kind: GrantTargetKind::Rank,
        target: "chief",
        class: "direction",
        workspace: "all",
        origin: GrantOrigin::HouseFile,
        entered_by: Some("0-chief"),
        entered_at: 10,
        entered_at_ns: 0,
    });
    assert!(!is_self_entered(&entry, &roster));
}
