use formation_store::contract::roster::{Rank, UnitKind};

use crate::app::roster::catalog;

const DISALLOWED_MODEL_NAMES: &[&str] = &[
    "sol", "opus", "neon", "luna", "terra", "haiku", "sonnet", "gpt", "gemini",
];

#[test]
fn shared_catalog_covers_all_ranks_and_units_without_aide_or_hardcoded_models() {
    let ranks = catalog::ranks();
    assert_eq!(ranks.len(), Rank::ALL.len());
    assert!(catalog::rank("aide").is_none());
    assert!(Rank::from_wire("aide").is_none());
    assert!(catalog::is_reserved_id("aide"));
    assert!(catalog::is_reserved_id("admiral"));
    assert!(catalog::is_reserved_id("general"));

    for rank in Rank::ALL {
        let def = catalog::rank_of(rank);
        assert_eq!(def.name, rank.as_str());
        assert_eq!(catalog::rank(rank.as_str()), Some(def));
        assert!(!def.grants_authority);
        assert!(!def.grants_routes);
        assert_eq!(def.model_policy, "external");
        let words: Vec<_> = serde_json::to_string(def)
            .unwrap()
            .to_ascii_lowercase()
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .map(ToOwned::to_owned)
            .collect();
        for model in DISALLOWED_MODEL_NAMES {
            assert!(
                !words.iter().any(|word| word == model),
                "rank {} must not hardcode model {model}",
                def.name
            );
        }
    }

    let units = catalog::units();
    assert_eq!(units.len(), UnitKind::ALL.len());
    for kind in UnitKind::ALL {
        let def = catalog::unit_of(kind);
        assert_eq!(def.name, kind.as_str());
        assert_eq!(catalog::unit(kind.as_str()), Some(def));
        assert!(def.reserved_id);
        assert!(catalog::is_reserved_id(kind.as_str()));
        assert!(!def.grants_routes);
        assert_eq!(def.model_policy, "external");
        assert_eq!(
            def.commander,
            catalog::commander_rank(kind).as_str(),
            "commander mismatch for {}",
            def.name
        );
        let allowed_names: Vec<_> = catalog::allowed_parent_kinds(kind)
            .iter()
            .map(UnitKind::as_str)
            .collect();
        assert_eq!(def.allowed_parents, allowed_names.as_slice());
        let words: Vec<_> = serde_json::to_string(def)
            .unwrap()
            .to_ascii_lowercase()
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .map(ToOwned::to_owned)
            .collect();
        for model in DISALLOWED_MODEL_NAMES {
            assert!(
                !words.iter().any(|word| word == model),
                "unit {} must not hardcode model {model}",
                def.name
            );
        }
    }
}

#[test]
fn shared_catalog_rules_pin_staffing_limits() {
    let general = catalog::rank_of(Rank::General);
    assert!(general.human_operator);
    assert!(!general.has_seat);
    assert_eq!(general.max_per_group, Some(1));

    let colonel = catalog::rank_of(Rank::Colonel);
    assert!(colonel.has_seat);
    assert!(!colonel.human_operator);
    assert_eq!(colonel.max_per_group, Some(1));
    assert_eq!(colonel.commands_unit, Some("battalion"));

    let major = catalog::rank_of(Rank::Major);
    assert!(major.has_seat);
    assert!(major.advisory);
    assert_eq!(major.commands_unit, None);
    assert_eq!(major.reports_to, &["colonel"]);

    let sergeant = catalog::rank_of(Rank::Sergeant);
    assert_eq!(sergeant.max_privates, Some(2));
    assert!(sergeant.counts_toward_squad_limit);
    assert!(sergeant.inherits_platoon_provider);

    let private = catalog::rank_of(Rank::Private);
    assert!(!private.has_seat);
    assert!(!private.human_operator);
    assert!(private.counts_toward_squad_limit);
    assert!(private.inherits_platoon_provider);
    assert!(private.eligible_commands.is_empty());

    let battalion = catalog::unit_of(UnitKind::Battalion);
    assert_eq!(battalion.max_per_group, Some(1));
    assert_eq!(battalion.max_platoons, None);
    assert!(battalion.may_mix_providers);

    let company = catalog::unit_of(UnitKind::Company);
    assert!(company.optional);
    assert_eq!(company.min_platoons, Some(1));
    assert_eq!(company.max_platoons, Some(5));
    assert!(company.may_mix_providers);

    let platoon = catalog::unit_of(UnitKind::Platoon);
    assert!(platoon.unique_repo);
    assert!(!platoon.may_mix_providers);
    assert_eq!(platoon.modes, &["attack", "defend"]);

    let squad = catalog::unit_of(UnitKind::Squad);
    assert_eq!(squad.max_members, Some(3));
    assert_eq!(squad.max_privates, Some(2));
    assert!(!squad.may_mix_providers);
}
