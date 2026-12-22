//! Unit tests for rendered rule sizes and control-character escaping.

#![allow(
    clippy::expect_used,
    reason = "unit test assertions panic on unexpected fixture failures"
)]

use formation_store::RosterSeat;
use formation_store::contract::{RuleLifetime, RuleOrigin, RuleRecord};

use crate::app::grant::binding::{
    MAX_SEAT_BYTES, MAX_SEAT_RULES, RuleView, SeatRuleGroup, SeatRuleList, format_rule_line,
    format_seat_list, seat_rules, seat_size_warnings,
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

fn listed_view(id: &str, text: &str) -> RuleView {
    RuleView {
        id: id.to_owned(),
        rule: text.to_owned(),
        to: vec!["chief".to_owned()],
        workspaces: vec!["all".to_owned()],
        about: vec!["drain".to_owned()],
        source: "chat 2026-12-07".to_owned(),
        supersedes: Vec::new(),
        instead_of: Vec::new(),
        beside: Vec::new(),
        enforced_by: None,
        lifetime: RuleLifetime::Standing,
        origin: RuleOrigin::House,
        entered_by: Some("0-chief".to_owned()),
        entered_at: Some("2026-12-07T00:00:00Z".to_owned()),
        retired_by: Some("0-chief".to_owned()),
        retired_at: Some("2026-12-08T00:00:00Z".to_owned()),
    }
}

fn section_views(texts: &[&str]) -> Vec<RuleView> {
    texts.iter().map(|text| listed_view(text, text)).collect()
}

fn seat_list_of(global: &[&str], sections: &[Vec<&str>]) -> SeatRuleList {
    SeatRuleList {
        seat: "0-colonel".to_owned(),
        role: "colonel".to_owned(),
        workspace: None,
        filter_workspace: None,
        about: None,
        retired: true,
        rules: section_views(global),
        by_workspace: sections
            .iter()
            .enumerate()
            .map(|(index, texts)| SeatRuleGroup {
                workspace: format!("ws-{index}"),
                rules: section_views(texts),
                suppressed: Vec::new(),
            })
            .collect(),
    }
}

/// The pairwise form of `SeatRuleList::all_rules`, kept as the oracle for the hashed listing.
fn pairwise_listing(list: &SeatRuleList) -> Vec<&RuleView> {
    let mut records: Vec<&RuleView> = Vec::new();
    let sections =
        std::iter::once(&list.rules).chain(list.by_workspace.iter().map(|group| &group.rules));
    for rules in sections {
        for (index, rule) in rules.iter().enumerate() {
            let here = rules[..=index]
                .iter()
                .filter(|other| *other == rule)
                .count();
            if records.iter().filter(|other| **other == rule).count() < here {
                records.push(rule);
            }
        }
    }
    records
}

#[test]
fn seat_listing_counts_each_line_by_its_largest_count_in_one_section() {
    // A line stands once per copy in the section that holds the most copies of it. Sections
    // after the first add only the copies beyond that count, in display order.
    // Seat-wide lines, workspace sections, and the expected display order.
    type Case<'a> = (Vec<&'a str>, Vec<Vec<&'a str>>, Vec<&'a str>);
    let cases: Vec<Case<'_>> = vec![
        (
            vec!["a", "a"],
            vec![vec!["a", "a", "a"], vec!["a"]],
            vec!["a", "a", "a"],
        ),
        (
            vec!["x"],
            vec![vec!["a", "b", "a"], vec!["b", "a"]],
            vec!["x", "a", "b", "a"],
        ),
        (vec![], vec![vec!["a"], vec!["a"], vec!["a"]], vec!["a"]),
    ];
    for (global, sections, expected) in cases {
        let list = seat_list_of(&global, &sections);
        let texts: Vec<&str> = list
            .all_rules()
            .iter()
            .map(|rule| rule.rule.as_str())
            .collect();
        assert_eq!(texts, expected, "{global:?} {sections:?}");
        assert_eq!(list.all_rules(), pairwise_listing(&list));
    }
}

#[test]
fn seat_listing_matches_the_pairwise_form_on_every_small_shape() {
    // Every section of up to three lines over two values, placed as the seat-wide list and as up
    // to two workspace sections: 15 shapes, 15^3 lists.
    let mut shapes: Vec<Vec<&str>> = vec![Vec::new()];
    for len in 1..=3_u32 {
        for bits in 0..(1_u32 << len) {
            shapes.push(
                (0..len)
                    .map(|index| if ((bits >> index) & 1) == 0 { "a" } else { "b" })
                    .collect(),
            );
        }
    }
    for global in &shapes {
        for first in &shapes {
            for second in &shapes {
                let list = seat_list_of(global, &[first.clone(), second.clone()]);
                assert_eq!(list.all_rules(), pairwise_listing(&list));
            }
        }
    }
}
