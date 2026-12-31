use formation_store::contract::roster::{
    PLATOON_PLAN_VERSION, PlanAdvisor, PlanPrivate, PlanUnit, PlatoonMode, PlatoonPlan, Rank,
    UnitKind,
};
use serde_json::json;

use crate::Env;
use crate::app::group::{Command, Outcome, exec};
use crate::app::roster::{PlanError, validate_plan};

fn battalion(id: &str) -> PlanUnit {
    PlanUnit {
        id: id.to_owned(),
        kind: UnitKind::Battalion,
        parent: None,
        repo: None,
        provider: None,
        mode: None,
        seat: None,
        model: None,
        effort: None,
        privates: Vec::new(),
    }
}

fn company(id: &str, parent: &str) -> PlanUnit {
    PlanUnit {
        id: id.to_owned(),
        kind: UnitKind::Company,
        parent: Some(parent.to_owned()),
        repo: None,
        provider: None,
        mode: None,
        seat: None,
        model: None,
        effort: None,
        privates: Vec::new(),
    }
}

fn platoon(id: &str, parent: &str, repo: &str, provider: &str, mode: PlatoonMode) -> PlanUnit {
    PlanUnit {
        id: id.to_owned(),
        kind: UnitKind::Platoon,
        parent: Some(parent.to_owned()),
        repo: Some(repo.to_owned()),
        provider: Some(provider.to_owned()),
        mode: Some(mode),
        seat: None,
        model: None,
        effort: None,
        privates: Vec::new(),
    }
}

fn squad(id: &str, parent: &str, provider: Option<&str>, privates: Vec<PlanPrivate>) -> PlanUnit {
    PlanUnit {
        id: id.to_owned(),
        kind: UnitKind::Squad,
        parent: Some(parent.to_owned()),
        repo: None,
        provider: provider.map(ToOwned::to_owned),
        mode: None,
        seat: None,
        model: None,
        effort: None,
        privates,
    }
}

fn helper(id: &str, provider: Option<&str>) -> PlanPrivate {
    PlanPrivate {
        id: id.to_owned(),
        provider: provider.map(ToOwned::to_owned),
        model: None,
        effort: None,
    }
}

fn example_plan() -> PlatoonPlan {
    PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: Some("g-23".to_owned()),
        units: vec![
            battalion("hq"),
            platoon("orbit", "hq", "orbit", "codex", PlatoonMode::Attack),
            platoon(
                "formation",
                "hq",
                "formation",
                "claude",
                PlatoonMode::Attack,
            ),
            platoon("scribe", "hq", "scribe", "codex", PlatoonMode::Defend),
            platoon("canon", "hq", "canon", "claude", PlatoonMode::Defend),
        ],
        advisors: vec![PlanAdvisor {
            id: "architecture".to_owned(),
            rank: Rank::Major,
            subject: "architecture".to_owned(),
            parent: None,
            seat: None,
            provider: None,
            model: None,
            effort: None,
        }],
    }
}

#[test]
fn opening_example_expands_to_eight_agent_seats_one_general_colonel_major_and_no_aide() {
    let bytes = serde_json::to_vec(&example_plan()).unwrap();
    let expanded = exec(&Env::default(), Command::CheckPlan(bytes), |result| {
        let Outcome::Plan(plan) = result.unwrap() else {
            panic!("expected expanded plan outcome");
        };
        plan
    });

    assert_eq!(expanded.human_general, 1);
    assert_eq!(expanded.agent_seats, 8);
    assert_eq!(expanded.seats.len(), 8);
    assert_eq!(expanded.privates, 0);
    assert!(!expanded.routes_granted);

    assert_eq!(expanded.rank_counts.get("colonel"), Some(&1));
    assert_eq!(expanded.rank_counts.get("major"), Some(&1));
    assert_eq!(expanded.rank_counts.get("lieutenant"), Some(&4));
    assert_eq!(expanded.rank_counts.get("sergeant"), Some(&2));
    assert_eq!(expanded.rank_counts.get("captain"), None);
    assert_eq!(expanded.rank_counts.get("general"), None);
    assert_eq!(expanded.rank_counts.get("private"), None);
    assert_eq!(expanded.rank_counts.get("aide"), None);

    let names: Vec<_> = expanded
        .seats
        .iter()
        .map(|seat| seat.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "0-colonel",
            "0-maj-architecture",
            "orbit-lt",
            "orbit-sgt-1",
            "formation-lt",
            "formation-sgt-1",
            "scribe-lt",
            "canon-lt",
        ]
    );
    assert_eq!(expanded.seats[0].reports_to, "general");
    assert_eq!(expanded.seats[1].reports_to, "0-colonel");
    assert!(expanded.seats[1].advisory);
    assert_eq!(expanded.seats[3].reports_to, "orbit-lt");
    assert_eq!(expanded.seats[5].reports_to, "formation-lt");
}

#[test]
fn rejects_duplicate_repos_cycles_invalid_parents_reserved_ids_and_aide() {
    // Duplicate repo across two platoons.
    let mut dup_repo = example_plan();
    dup_repo.units[2].repo = Some("orbit".to_owned());
    assert!(matches!(
        validate_plan(&dup_repo),
        Err(PlanError::DuplicateRepo { ref repo, .. }) if repo == "orbit"
    ));

    // Self-cycle and two-node cycle.
    let mut self_cycle = example_plan();
    self_cycle.units[1].parent = Some("orbit".to_owned());
    assert!(matches!(
        validate_plan(&self_cycle),
        Err(PlanError::ParentCycle { .. })
    ));

    let mut pair_cycle = example_plan();
    pair_cycle.units.push(company("alpha", "beta"));
    pair_cycle.units.push(company("beta", "alpha"));
    assert!(matches!(
        validate_plan(&pair_cycle),
        Err(PlanError::ParentCycle { .. })
    ));

    // Invalid parents across unit kinds and advisors.
    let mut squad_under_battalion = example_plan();
    squad_under_battalion
        .units
        .push(squad("orphan", "hq", None, Vec::new()));
    assert!(matches!(
        validate_plan(&squad_under_battalion),
        Err(PlanError::InvalidParent {
            kind: UnitKind::Squad,
            ..
        })
    ));

    let mut platoon_under_platoon = example_plan();
    platoon_under_platoon.units[2].parent = Some("orbit".to_owned());
    assert!(matches!(
        validate_plan(&platoon_under_platoon),
        Err(PlanError::InvalidParent {
            kind: UnitKind::Platoon,
            ..
        })
    ));

    let mut unknown_parent = example_plan();
    unknown_parent.units[1].parent = Some("missing".to_owned());
    assert!(matches!(
        validate_plan(&unknown_parent),
        Err(PlanError::UnknownParent { .. })
    ));

    let mut bad_advisor_parent = example_plan();
    bad_advisor_parent.advisors[0].parent = Some("orbit".to_owned());
    assert!(matches!(
        validate_plan(&bad_advisor_parent),
        Err(PlanError::InvalidAdvisorParent { .. })
    ));

    let mut bad_advisor_rank = example_plan();
    bad_advisor_rank.advisors[0].rank = Rank::Captain;
    assert!(matches!(
        validate_plan(&bad_advisor_rank),
        Err(PlanError::InvalidAdvisorRank { .. })
    ));

    // Reserved unit kind and operator IDs rejected for units, group, advisors, seats, privates.
    for reserved in [
        "army-group",
        "battalion",
        "company",
        "platoon",
        "squad",
        "admiral",
        "general",
        "aide",
    ] {
        let mut reserved_unit = example_plan();
        reserved_unit.units[1].id = reserved.to_owned();
        assert!(
            matches!(
                validate_plan(&reserved_unit),
                Err(PlanError::ReservedId { kind: "unit", .. })
            ),
            "expected reserved unit id rejection for {reserved}"
        );

        let mut reserved_seat = example_plan();
        reserved_seat.units[1].seat = Some(reserved.to_owned());
        assert!(
            matches!(
                validate_plan(&reserved_seat),
                Err(PlanError::ReservedId { kind: "seat", .. })
            ),
            "expected reserved seat id rejection for {reserved}"
        );
    }

    // Decoding an `aide` rank in JSON is refused cleanly.
    let aide_doc = json!({
        "version": 1,
        "units": [{"id": "hq", "kind": "battalion"}],
        "advisors": [{"id": "assistant", "rank": "aide", "subject": "relay"}],
    });
    let aide_bytes = serde_json::to_vec(&aide_doc).unwrap();
    let error = exec(
        &Env::default(),
        Command::CheckPlan(aide_bytes),
        |result| match result {
            Err(error) => error,
            Ok(_) => panic!("expected invalid_plan error for aide rank"),
        },
    );
    assert_eq!(error.code(), "invalid_plan");
}

#[test]
fn allows_mixed_companies_and_two_same_family_privates_without_adding_seats() {
    let plan = PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: Some("g-24".to_owned()),
        units: vec![
            battalion("hq"),
            company("core", "hq"),
            platoon("orbit", "core", "orbit", "codex", PlatoonMode::Attack),
            squad(
                "scheduler",
                "orbit",
                Some("codex"),
                vec![helper("helper-1", Some("codex")), helper("helper-2", None)],
            ),
            platoon(
                "formation",
                "core",
                "formation",
                "claude",
                PlatoonMode::Defend,
            ),
        ],
        advisors: Vec::new(),
    };

    let expanded = validate_plan(&plan).unwrap();
    // Colonel + captain + 2 lieutenants + 1 sergeant = 5 agent seats (0 seats for the 2 privates).
    assert_eq!(expanded.agent_seats, 5);
    assert_eq!(expanded.privates, 2);
    assert_eq!(expanded.rank_counts.get("private"), None);
    assert!(!expanded.routes_granted);

    let expanded_squad = expanded
        .units
        .iter()
        .find(|unit| unit.id == "scheduler")
        .unwrap();
    assert_eq!(expanded_squad.members, 3);
    assert_eq!(expanded_squad.privates.len(), 2);
    assert!(expanded_squad.privates.iter().all(|item| !item.has_seat));
    assert!(
        expanded_squad
            .privates
            .iter()
            .all(|item| item.provider == "codex")
    );
    assert!(
        expanded_squad
            .privates
            .iter()
            .all(|item| item.reports_to == "orbit-sgt-1")
    );
}

#[test]
fn rejects_mixed_platoon_third_private_and_sixth_company_platoon_while_allowing_six_independent() {
    // Mixed provider on squad inside a codex platoon.
    let mixed_squad = PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: None,
        units: vec![
            battalion("hq"),
            platoon("orbit", "hq", "orbit", "codex", PlatoonMode::Attack),
            squad("scheduler", "orbit", Some("claude"), Vec::new()),
        ],
        advisors: Vec::new(),
    };
    assert!(matches!(
        validate_plan(&mixed_squad),
        Err(PlanError::MixedPlatoonProvider { .. })
    ));

    // Mixed provider on a private inside a codex platoon.
    let mixed_private = PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: None,
        units: vec![
            battalion("hq"),
            platoon("orbit", "hq", "orbit", "codex", PlatoonMode::Attack),
            squad(
                "scheduler",
                "orbit",
                Some("codex"),
                vec![helper("helper-1", Some("claude"))],
            ),
        ],
        advisors: Vec::new(),
    };
    assert!(matches!(
        validate_plan(&mixed_private),
        Err(PlanError::MixedPlatoonProvider { .. })
    ));

    // Third private in a squad exceeds the three-member limit.
    let third_private = PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: None,
        units: vec![
            battalion("hq"),
            platoon("orbit", "hq", "orbit", "codex", PlatoonMode::Attack),
            squad(
                "scheduler",
                "orbit",
                Some("codex"),
                vec![
                    helper("helper-1", None),
                    helper("helper-2", None),
                    helper("helper-3", None),
                ],
            ),
        ],
        advisors: Vec::new(),
    };
    assert!(matches!(
        validate_plan(&third_private),
        Err(PlanError::TooManyPrivates {
            count: 3,
            max: 2,
            ..
        })
    ));

    // Company with 5 platoons is valid; a 6th company platoon is rejected.
    let mut five_company = PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: None,
        units: vec![battalion("hq"), company("alpha", "hq")],
        advisors: Vec::new(),
    };
    for index in 1..=5 {
        let provider = if index % 2 == 0 { "claude" } else { "codex" };
        five_company.units.push(platoon(
            &format!("repo-{index}"),
            "alpha",
            &format!("repo-{index}"),
            provider,
            PlatoonMode::Defend,
        ));
    }
    assert!(validate_plan(&five_company).is_ok());

    let mut six_company = five_company;
    six_company.units.push(platoon(
        "repo-6",
        "alpha",
        "repo-6",
        "codex",
        PlatoonMode::Defend,
    ));
    assert!(matches!(
        validate_plan(&six_company),
        Err(PlanError::CompanyPlatoonCount {
            count: 6,
            min: 1,
            max: 5,
            ..
        })
    ));

    // Six independent platoons directly under the battalion are valid.
    let mut six_independent = PlatoonPlan {
        version: PLATOON_PLAN_VERSION,
        group: None,
        units: vec![battalion("hq")],
        advisors: Vec::new(),
    };
    for index in 1..=6 {
        let provider = if index % 2 == 0 { "claude" } else { "codex" };
        six_independent.units.push(platoon(
            &format!("repo-{index}"),
            "hq",
            &format!("repo-{index}"),
            provider,
            PlatoonMode::Defend,
        ));
    }
    let expanded = validate_plan(&six_independent).unwrap();
    assert_eq!(expanded.agent_seats, 7); // 1 colonel + 6 lieutenants
    assert_eq!(expanded.rank_counts.get("colonel"), Some(&1));
    assert_eq!(expanded.rank_counts.get("lieutenant"), Some(&6));
    assert!(!expanded.routes_granted);
}

#[test]
fn rejects_private_ids_repeated_across_squads_or_colliding_with_unit_or_advisor_ids() {
    // Same private id in two different squads under one platoon.
    let mut cross_squad = example_plan();
    cross_squad
        .units
        .push(squad("s1", "orbit", None, vec![helper("h1", None)]));
    cross_squad
        .units
        .push(squad("s2", "orbit", None, vec![helper("h1", None)]));
    assert!(matches!(
        validate_plan(&cross_squad),
        Err(PlanError::DuplicateId {
            kind: "private",
            ref id,
        }) if id == "h1"
    ));

    // Private id equal to a unit id (the battalion `hq`).
    let mut unit_collision = example_plan();
    unit_collision
        .units
        .push(squad("s1", "orbit", None, vec![helper("hq", None)]));
    assert!(matches!(
        validate_plan(&unit_collision),
        Err(PlanError::DuplicateId {
            kind: "private",
            ref id,
        }) if id == "hq"
    ));

    // Private id equal to an advisor id.
    let mut advisor_collision = example_plan();
    advisor_collision.units.push(squad(
        "s1",
        "orbit",
        None,
        vec![helper("architecture", None)],
    ));
    assert!(matches!(
        validate_plan(&advisor_collision),
        Err(PlanError::DuplicateId {
            kind: "private",
            ref id,
        }) if id == "architecture"
    ));

    // Distinct private ids across squads are still accepted.
    let mut distinct = example_plan();
    distinct
        .units
        .push(squad("s1", "orbit", None, vec![helper("h1", None)]));
    distinct
        .units
        .push(squad("s2", "orbit", None, vec![helper("h2", None)]));
    let expanded = validate_plan(&distinct).unwrap();
    assert_eq!(expanded.privates, 2);
}
