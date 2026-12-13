//! Unit tests for rendered rule sizes and control-character escaping.

#![allow(
    clippy::expect_used,
    reason = "unit test assertions panic on unexpected fixture failures"
)]

use formation_store::RosterSeat;
use formation_store::contract::{RuleLifetime, RuleOrigin, RuleRecord};

use crate::app::grant::binding::{
    MAX_SEAT_BYTES, MAX_SEAT_RULES, SeatRuleList, format_rule_line, format_seat_list, seat_rules,
    seat_size_warnings,
};
use crate::app::grant::house::MAX_RULE_WORKSPACES;

fn seat(name: &str, role: &str, workspace: Option<&str>) -> RosterSeat {
    RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: workspace.map(str::to_owned),
        workspaces: workspace.into_iter().map(str::to_owned).collect(),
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

fn assigned_seat(name: &str, primary: Option<&str>, workspaces: &[&str]) -> RosterSeat {
    let mut seat = seat(name, "captain", primary);
    seat.workspaces = workspaces.iter().map(|ws| (*ws).to_owned()).collect();
    seat
}

fn rule_ids(list: &SeatRuleList) -> Vec<&str> {
    list.rules.iter().map(|rule| rule.id.as_str()).collect()
}

#[test]
fn rule_list_resolves_a_seat_against_every_assigned_workspace() {
    let paired = assigned_seat("orbit-capt", Some("orbit"), &["scribe"]);
    let only = assigned_seat("web-capt", None, &["docs", "site"]);
    let rules = vec![
        rule_record(
            1,
            "r-orbit",
            &["captain"],
            &["orbit"],
            &["drain"],
            "Orbit.",
            &[],
        ),
        rule_record(
            2,
            "r-scribe",
            &["captain"],
            &["scribe"],
            &["drain"],
            "Scribe.",
            &[],
        ),
        rule_record(
            3,
            "r-docs",
            &["captain"],
            &["docs"],
            &["drain"],
            "Docs.",
            &[],
        ),
        rule_record(
            4,
            "r-site",
            &["captain"],
            &["site"],
            &["drain"],
            "Site.",
            &[],
        ),
        rule_record(5, "r-all", &["captain"], &["all"], &["drain"], "All.", &[]),
    ];

    // Unfiltered, a seat sees the rules of all its workspaces in one flat list, never grouped.
    let list = seat_rules(&paired, &rules, None, None, false);
    assert_eq!(rule_ids(&list), ["r-orbit", "r-scribe", "r-all"]);
    assert!(list.by_workspace.is_empty());
    let list = seat_rules(&only, &rules, None, None, false);
    assert_eq!(rule_ids(&list), ["r-docs", "r-site", "r-all"]);
    assert!(list.by_workspace.is_empty());

    // Filtering by an assigned workspace keeps that workspace's rules.
    let list = seat_rules(&paired, &rules, Some("scribe"), None, false);
    assert_eq!(rule_ids(&list), ["r-scribe", "r-all"]);
    let list = seat_rules(&only, &rules, Some("site"), None, false);
    assert_eq!(rule_ids(&list), ["r-site", "r-all"]);

    // A workspace the seat is not assigned only shows rules that name the seat itself.
    let list = seat_rules(&only, &rules, Some("orbit"), None, false);
    assert!(list.rules.is_empty());
}

#[test]
fn size_warnings_count_the_rules_of_every_assigned_workspace() {
    let paired = assigned_seat("orbit-capt", Some("orbit"), &["scribe"]);
    let rules: Vec<RuleRecord> = (0..=MAX_SEAT_RULES)
        .map(|index| {
            let workspace = if index % 2 == 0 { "orbit" } else { "scribe" };
            rule_record(
                i64::try_from(index).expect("small index"),
                &format!("rule-{index}"),
                &["captain"],
                &[workspace],
                &["drain"],
                "Short.",
                &[],
            )
        })
        .collect();
    let warnings = seat_size_warnings(&[paired], &rules);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].rules, MAX_SEAT_RULES + 1);
}

#[test]
fn size_warnings_match_group_width_and_rendered_bytes() {
    let seats = roster();
    let max_workspaces: Vec<String> = (1..=MAX_RULE_WORKSPACES)
        .map(|index| format!("ws-{index:02}"))
        .collect();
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

#[test]
fn warning_counts_match_human_rendering_at_both_sides_of_each_limit() {
    let seats = roster();
    let chief = &seats[0];
    // Multi-byte text, a rule repeated in two workspace groups, and a scoped suppression.
    let build = |padding: usize| {
        vec![
            rule_record(
                1,
                "global-drain",
                &["chief"],
                &["all"],
                &["drain"],
                &format!("Démarrer les drains — 日本語 {}", "x".repeat(padding)),
                &[],
            ),
            rule_record(
                2,
                "scoped-drain",
                &["chief"],
                &["orbit", "site"],
                &["drain", "wake"],
                "Coordonner les drains ✓.",
                &["global-drain"],
            ),
        ]
    };
    let render =
        |rules: &[RuleRecord]| format_seat_list(&seat_rules(chief, rules, None, None, false));

    let base = render(&build(0));
    assert!(base.contains("not here: global-drain\n"), "{base:?}");
    assert_eq!(base.matches("scoped-drain").count(), 2, "{base:?}");
    assert!(base.len() > base.chars().count());
    let padding = MAX_SEAT_BYTES - base.len();

    let at_limit = build(padding);
    assert_eq!(render(&at_limit).len(), MAX_SEAT_BYTES);
    assert!(seat_size_warnings(&seats, &at_limit).is_empty());

    let over = build(padding + 1);
    let over_rendered = render(&over);
    assert_eq!(over_rendered.len(), MAX_SEAT_BYTES + 1);
    let warnings = seat_size_warnings(&seats, &over);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].bytes, over_rendered.len());
    // The scoped rule prints once per workspace copy but counts once as a rule.
    assert_eq!(warnings[0].rules, 2);

    // Rule threshold: distinct IDs, with the other limit well within bounds.
    let many = |count: usize| -> Vec<RuleRecord> {
        (1..=count)
            .map(|index| {
                rule_record(
                    i64::try_from(index).expect("rule index fits i64"),
                    &format!("rule-{index:02}"),
                    &["chief"],
                    &["orbit", "site", "docs"],
                    &["drain"],
                    "Ré.",
                    &[],
                )
            })
            .collect()
    };
    let at_rules = many(MAX_SEAT_RULES);
    assert!(render(&at_rules).len() < MAX_SEAT_BYTES);
    assert!(seat_size_warnings(&seats, &at_rules).is_empty());
    let over_rules = many(MAX_SEAT_RULES + 1);
    let rule_warnings = seat_size_warnings(&seats, &over_rules);
    assert_eq!(rule_warnings.len(), 1);
    assert_eq!(rule_warnings[0].rules, MAX_SEAT_RULES + 1);
    assert_eq!(rule_warnings[0].bytes, render(&over_rules).len());
}
