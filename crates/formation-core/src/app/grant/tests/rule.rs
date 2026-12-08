//! Unit tests for version 2 house catalog validation, rule binding and size limits.

#![allow(
    clippy::expect_used,
    reason = "unit test assertions panic on unexpected fixture failures"
)]

use formation_store::RosterSeat;
use formation_store::contract::{RuleLifetime, RuleOrigin, RuleRecord};

use crate::app::grant::binding::{
    MAX_SEAT_BYTES, MAX_SEAT_RULES, format_rule_line, format_seat_list, seat_rules,
    seat_size_warnings, unstaffed_workspaces,
};
use crate::app::grant::house::{self, MAX_RULE_WORKSPACES};

fn seat(name: &str, role: &str, workspace: Option<&str>) -> RosterSeat {
    RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: workspace.map(str::to_owned),
        model: None,
        effort: None,
        record: None,
        reports_to: None,
    }
}

fn roster() -> Vec<RosterSeat> {
    vec![
        seat("0-chief", "chief", None),
        seat("orbit-capt", "captain", Some("orbit")),
        seat("site-capt", "captain", Some("site")),
        seat("docs-capt", "captain", Some("docs")),
    ]
}

fn rule_record(
    seq: i64,
    id: &str,
    to: &[&str],
    workspaces: &[&str],
    about: &[&str],
    rule: &str,
    instead_of: &[&str],
) -> RuleRecord {
    RuleRecord {
        seq,
        id: id.to_owned(),
        rule: rule.to_owned(),
        to: to.iter().map(|item| (*item).to_owned()).collect(),
        workspaces: workspaces.iter().map(|item| (*item).to_owned()).collect(),
        about: about.iter().map(|item| (*item).to_owned()).collect(),
        source: "chat 2026-12-07".to_owned(),
        supersedes: Vec::new(),
        instead_of: instead_of.iter().map(|item| (*item).to_owned()).collect(),
        beside: Vec::new(),
        enforced_by: None,
        lifetime: RuleLifetime::Standing,
        origin: RuleOrigin::House,
        entered_by: Some("0-chief".to_owned()),
        entered_at: 100,
        entered_at_ns: 0,
        retired_at: None,
        retired_by: None,
    }
}

#[test]
fn version_two_catalog_validates_subjects_and_rules_offline_and_online() {
    let valid = r#"{
        "version": 2,
        "subjects": [
            {"name": "drain", "covers": "Starting and winding down drains"},
            {"name": "refresh", "covers": "Compacting and refreshing seats"}
        ],
        "rules": [
            {
                "id": "admiral-starts-drains",
                "to": ["captain", "chief"],
                "about": ["drain"],
                "rule": "The admiral starts drains; say once that one is needed.",
                "source": "chat 2026-12-07"
            },
            {
                "id": "captain-starts-drains",
                "to": ["captain"],
                "workspace": ["site", "docs"],
                "about": ["drain"],
                "rule": "Start your workspace drain yourself.",
                "source": "chat 2026-12-07",
                "instead_of": ["admiral-starts-drains"]
            },
            {
                "id": "everyone-refreshes",
                "to": "all",
                "workspace": "all",
                "about": ["refresh"],
                "rule": "Refresh before context fills.",
                "source": "chat 2026-12-07"
            }
        ]
    }"#;
    let checked = house::check(valid.as_bytes()).expect("valid v2 catalog checks offline");
    assert_eq!(checked.version, 2);
    assert_eq!(checked.subjects, 2);
    assert_eq!(checked.rules, 3);

    let file = house::decode(valid.as_bytes())
        .expect("valid v2 catalog decodes")
        .validate(&roster())
        .expect("valid v2 catalog validates against roster");
    assert_eq!(file.rules[0].workspaces, ["all"]);
    assert_eq!(file.rules[1].workspaces, ["site", "docs"]);
    assert_eq!(file.rules[2].to, ["all"]);
    assert!(unstaffed_workspaces(&roster(), &file.rules).is_empty());
}

#[test]
fn malformed_v2_rules_and_subjects_refuse_with_expected_codes() {
    let over_240 = "a".repeat(241);
    let over_workspaces = (1..=MAX_RULE_WORKSPACES + 1)
        .map(|index| format!(r#""ws-{index:02}""#))
        .collect::<Vec<_>>()
        .join(",");
    let cases = [
        (
            r#"{"version":2,"subjects":[{"name":"bad name","covers":"x"}]}"#,
            "invalid_subject",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"},{"name":"drain","covers":"y"}]}"#,
            "subject_exists",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x","class":"operator"}]}"#,
            "invalid_grants_file",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"}],"rules":[
                {"id":"r1","to":["chief"],"about":["drain"],"rule":"One.","source":"s"},
                {"id":"r1","to":["chief"],"about":["drain"],"rule":"Two.","source":"s"}
            ]}"#,
            "rule_exists",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"}],"rules":[
                {"id":"r1","to":["chief"],"about":["missing"],"rule":"One.","source":"s"}
            ]}"#,
            "unknown_subject",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"}],"rules":[
                {"id":"r1","to":["bad seat!"],"about":["drain"],"rule":"One.","source":"s"}
            ]}"#,
            "unknown_rank",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"}],"rules":[
                {"id":"r1","to":["chief"],"about":["drain"],"rule":"line 1\nline 2","source":"s"}
            ]}"#,
            "rule_too_long",
        ),
        (
            &format!(
                r#"{{"version":2,"subjects":[{{"name":"drain","covers":"x"}}],"rules":[
                    {{"id":"r1","to":["chief"],"about":["drain"],"rule":"{over_240}","source":"s"}}
                ]}}"#
            ),
            "rule_too_long",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"}],"rules":[
                {"id":"r1","to":["chief"],"about":["drain"],"rule":"One.","source":"s",
                 "instead_of":["r1"]}
            ]}"#,
            "invalid_rule",
        ),
        (
            r#"{"version":2,"subjects":[{"name":"drain","covers":"x"}],"rules":[
                {"id":"r1","to":["chief"],"workspace":[],"about":["drain"],
                 "rule":"One.","source":"s"}
            ]}"#,
            "invalid_workspace",
        ),
        (
            &format!(
                r#"{{"version":2,"subjects":[{{"name":"drain","covers":"x"}}],"rules":[
                    {{"id":"r1","to":["chief"],"workspace":[{over_workspaces}],"about":["drain"],
                     "rule":"One.","source":"s"}}
                ]}}"#
            ),
            "invalid_workspace",
        ),
    ];
    for (doc, expected) in cases {
        let offline = house::check(doc.as_bytes()).map_err(|err| err.code());
        assert_eq!(offline.err(), Some(expected), "offline: {doc}");
        let online = house::decode(doc.as_bytes())
            .and_then(|decoded| decoded.validate(&roster()))
            .map_err(|err| err.code());
        assert_eq!(online.err(), Some(expected), "online: {doc}");
    }
}

#[test]
fn seat_binding_scopes_by_rank_workspace_and_instead_of() {
    let seats = roster();
    let rules = vec![
        rule_record(
            1,
            "admiral-starts-drains",
            &["captain", "chief"],
            &["all"],
            &["drain"],
            "The admiral starts drains.",
            &[],
        ),
        rule_record(
            2,
            "captain-starts-drains",
            &["captain"],
            &["site", "docs"],
            &["drain"],
            "Start your own drain.",
            &["admiral-starts-drains"],
        ),
        rule_record(
            3,
            "chief-site-note",
            &["chief"],
            &["site"],
            &["drain"],
            "Coordinate site drain timing.",
            &[],
        ),
    ];

    let ids = |seat_name: &str, ws: Option<&str>| -> Vec<String> {
        let target = seats
            .iter()
            .find(|item| item.name == seat_name)
            .expect("seat in fixture roster");
        seat_rules(target, &rules, ws, None, false)
            .all_rules()
            .into_iter()
            .map(|item| item.id.clone())
            .collect()
    };

    assert_eq!(ids("site-capt", None), ["captain-starts-drains"]);
    assert_eq!(ids("docs-capt", None), ["captain-starts-drains"]);
    assert_eq!(ids("orbit-capt", None), ["admiral-starts-drains"]);

    let chief = seat_rules(&seats[0], &rules, None, None, false);
    assert_eq!(chief.rules.len(), 1);
    assert_eq!(chief.rules[0].id, "admiral-starts-drains");
    assert_eq!(chief.by_workspace.len(), 1);
    assert_eq!(chief.by_workspace[0].workspace, "site");
    assert_eq!(chief.by_workspace[0].rules[0].id, "chief-site-note");
    assert!(format_seat_list(&chief).contains("\nsite:\nchief-site-note"));

    assert_eq!(
        ids("0-chief", Some("site")),
        ["admiral-starts-drains", "chief-site-note"]
    );
    assert_eq!(ids("0-chief", Some("orbit")), ["admiral-starts-drains"]);
}

#[test]
fn cross_room_list_resolves_a_scoped_exception_against_the_wider_rule() {
    let seats = roster();
    let rules = vec![
        rule_record(
            1,
            "wide-drains",
            &["chief"],
            &["all"],
            &["drain"],
            "Start drains yourself.",
            &[],
        ),
        rule_record(
            2,
            "site-drains",
            &["chief"],
            &["site"],
            &["drain"],
            "Ask the site captain to start drains.",
            &["wide-drains"],
        ),
    ];
    let chief = seat_rules(&seats[0], &rules, None, None, false);
    assert_eq!(chief.rules.len(), 1);
    assert_eq!(chief.rules[0].id, "wide-drains");
    assert_eq!(chief.by_workspace.len(), 1);
    assert_eq!(chief.by_workspace[0].workspace, "site");
    assert_eq!(chief.by_workspace[0].rules[0].id, "site-drains");
    assert_eq!(chief.by_workspace[0].suppressed, ["wide-drains"]);
    assert!(format_seat_list(&chief).contains("site:\nsite-drains"));
    assert!(format_seat_list(&chief).contains("  not here: wide-drains\n"));

    let ids = |ws: &str| -> Vec<String> {
        seat_rules(&seats[0], &rules, Some(ws), None, false)
            .all_rules()
            .into_iter()
            .map(|item| item.id.clone())
            .collect()
    };
    assert_eq!(ids("site"), ["site-drains"]);
    assert_eq!(ids("orbit"), ["wide-drains"]);

    // A subject filter that hides the replacement still reports where the wider rule is replaced.
    let other = seat_rules(&seats[0], &rules, None, Some("drain"), false);
    assert_eq!(other.rules[0].id, "wide-drains");
    assert_eq!(other.by_workspace[0].suppressed, ["wide-drains"]);
}

#[test]
fn seat_size_warnings_trigger_past_32_rules_or_8_kb() {
    let seats = roster();
    let mut thirty_three = Vec::new();
    for index in 1..=(MAX_SEAT_RULES + 1) {
        thirty_three.push(rule_record(
            i64::try_from(index).expect("rule index fits i64"),
            &format!("rule-{index:02}"),
            &["chief"],
            &["all"],
            &["drain"],
            "Short rule.",
            &[],
        ));
    }
    let warnings = seat_size_warnings(&seats, &thirty_three);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].seat, "0-chief");
    assert_eq!(warnings[0].rules, MAX_SEAT_RULES + 1);

    // 32 rules of 240 chars + metadata exceeds 8192 bytes even though count <= 32.
    let long_sentence = "x".repeat(240);
    let mut heavy = Vec::new();
    for index in 1..=MAX_SEAT_RULES {
        heavy.push(rule_record(
            i64::try_from(index).expect("rule index fits i64"),
            &format!("heavy-rule-{index:02}"),
            &["chief"],
            &["all"],
            &["drain"],
            &long_sentence,
            &[],
        ));
    }
    let warnings = seat_size_warnings(&seats, &heavy);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].seat, "0-chief");
    assert_eq!(warnings[0].rules, MAX_SEAT_RULES);
    assert!(warnings[0].bytes > MAX_SEAT_BYTES);
}

#[test]
fn rule_workspace_limit_accepts_max_and_size_warnings_match_group_width() {
    let seats = roster();
    let max_workspaces: Vec<String> = (1..=MAX_RULE_WORKSPACES)
        .map(|index| format!("ws-{index:02}"))
        .collect();
    let max_ws_json = max_workspaces
        .iter()
        .map(|ws| format!(r#""{ws}""#))
        .collect::<Vec<_>>()
        .join(",");
    let doc = format!(
        r#"{{"version":2,"subjects":[{{"name":"drain","covers":"x"}}],"rules":[
            {{"id":"wide-rule","to":["chief"],"workspace":[{max_ws_json}],"about":["drain"],
             "rule":"Short rule.","source":"s"}}
        ]}}"#
    );
    let checked = house::check(doc.as_bytes()).expect("max workspace count checks offline");
    assert_eq!(checked.rules, 1);
    let loaded = house::decode(doc.as_bytes())
        .expect("max workspace count decodes")
        .validate(&seats)
        .expect("max workspace count validates");
    assert_eq!(loaded.rules[0].workspaces.len(), MAX_RULE_WORKSPACES);

    // Multi-workspace width + scoped suppression produces the exact byte count of
    // `format_seat_list`.
    let ws_refs: Vec<&str> = max_workspaces.iter().map(String::as_str).collect();
    let rules = vec![
        rule_record(
            1,
            "global-drain",
            &["chief"],
            &["all"],
            &["drain"],
            "Start drains yourself.",
            &[],
        ),
        rule_record(
            2,
            "multi-ws-drain",
            &["chief"],
            &ws_refs,
            &["drain"],
            "Coordinate multi-workspace drains.",
            &["global-drain"],
        ),
    ];
    let chief = seat_rules(&seats[0], &rules, None, None, false);
    assert_eq!(chief.by_workspace.len(), MAX_RULE_WORKSPACES);
    assert_eq!(chief.by_workspace[0].suppressed, ["global-drain"]);
    let rendered = format_seat_list(&chief);
    assert!(rendered.len() > MAX_SEAT_BYTES);
    let warnings = seat_size_warnings(&seats, &rules);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].seat, "0-chief");
    assert_eq!(warnings[0].rules, 2);
    assert_eq!(warnings[0].bytes, rendered.len());

    // Direct size-warning check stays bounded even on a wider synthetic RuleRecord.
    let wide_names: Vec<String> = (1..=128).map(|index| format!("ws-{index:03}")).collect();
    let wide_refs: Vec<&str> = wide_names.iter().map(String::as_str).collect();
    let synthetic = vec![rule_record(
        1,
        "synthetic-wide",
        &["chief"],
        &wide_refs,
        &["drain"],
        "Short rule.",
        &[],
    )];
    let synthetic_warnings = seat_size_warnings(&seats, &synthetic);
    assert_eq!(synthetic_warnings.len(), 1);
    assert_eq!(synthetic_warnings[0].seat, "0-chief");
    assert_eq!(synthetic_warnings[0].rules, 1);
    assert!(synthetic_warnings[0].bytes > MAX_SEAT_BYTES);
}

#[test]
fn rule_list_escapes_control_characters_and_sizes_the_rendered_text() {
    let seats = roster();
    let stored = "Start\x1bdrains\x07now\x01end\x7fhere\twith-tab.";
    let rules = vec![rule_record(
        1,
        "evil-rule",
        &["chief"],
        &["all"],
        &["drain"],
        stored,
        &[],
    )];

    let chief = seat_rules(&seats[0], &rules, None, None, false);
    assert_eq!(chief.rules.len(), 1);
    assert_eq!(chief.rules[0].rule, stored);

    let line = format_rule_line(&chief.rules[0]);
    assert_eq!(line.lines().count(), 1);
    assert!(
        line.bytes().all(|byte| byte >= 0x20 || byte == b'\n'),
        "raw control in {line:?}"
    );
    assert!(line.contains("\\u{1b}"), "{line:?}");
    assert!(line.contains("\\u{7}"), "{line:?}");
    assert!(line.contains("\\u{1}"), "{line:?}");
    assert!(line.contains("\\u{7f}"), "{line:?}");
    assert!(line.contains("\\t"), "{line:?}");
    assert!(!line.contains('\x1b'));

    let rendered = format_seat_list(&chief);
    assert_eq!(rendered.lines().count(), 1);
    assert!(
        rendered.bytes().all(|byte| byte >= 0x20 || byte == b'\n'),
        "raw control in {rendered:?}"
    );
    assert!(rendered.contains("\\u{1b}"), "{rendered:?}");

    let warnings = seat_size_warnings(&seats, &rules);
    assert!(warnings.is_empty() || warnings[0].bytes == rendered.len());
    if warnings.is_empty() {
        let heavy: Vec<_> = (1..=MAX_SEAT_RULES)
            .map(|index| {
                rule_record(
                    i64::try_from(index).expect("rule index fits i64"),
                    &format!("evil-{index:02}"),
                    &["chief"],
                    &["all"],
                    &["drain"],
                    &"\x1b".repeat(200),
                    &[],
                )
            })
            .collect();
        let heavy_chief = seat_rules(&seats[0], &heavy, None, None, false);
        let heavy_rendered = format_seat_list(&heavy_chief);
        let heavy_warnings = seat_size_warnings(&seats, &heavy);
        assert_eq!(heavy_warnings.len(), 1);
        assert_eq!(heavy_warnings[0].bytes, heavy_rendered.len());
    }
}
