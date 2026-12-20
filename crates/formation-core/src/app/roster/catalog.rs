//! Single-source catalog of platoon-command rank and unit definitions.
//!
//! Both the pure platoon plan validator and the `rank` / `unit` CLI views read from this catalog.
//! Staffing model preferences remain external policy and are never hardcoded here.

use formation_store::contract::roster::{AIDE, GENERAL, PlatoonMode, Rank, Role, UnitKind};
use formation_store::contract::{ADMIRAL, GROUP_FORMAT_VERSION, StoreFormat};
use serde::Serialize;

/// Minimum member platoons in a company.
pub const COMPANY_MIN_PLATOONS: usize = 1;

/// Hard upper limit of member platoons in a company.
pub const COMPANY_MAX_PLATOONS: usize = 5;

/// Maximum members in a squad, including the sergeant.
pub const SQUAD_MAX_MEMBERS: usize = 3;

/// Maximum concurrent private subagents directed by one sergeant.
pub const SQUAD_MAX_PRIVATES: usize = SQUAD_MAX_MEMBERS - 1;

/// Maximum army groups per plan/session.
pub const MAX_ARMY_GROUPS_PER_GROUP: usize = 1;

/// Required number of battalions per group.
pub const BATTALIONS_PER_GROUP: usize = 1;

/// Maximum human generals per group.
pub const MAX_GENERALS_PER_GROUP: usize = 1;

/// Maximum colonels per group.
pub const MAX_COLONELS_PER_GROUP: usize = 1;

/// Marker indicating model lineups stay outside the core catalog.
pub const MODEL_POLICY: &str = "external";

/// Built-in platoon-command rank definitions in hierarchy order. There is no aide.
pub const RANKS: &[RankDefinition] = &[
    RankDefinition {
        name: "general",
        rank: Rank::General,
        short_form: None,
        echelon: Some(5),
        commands_unit: Some("army-group"),
        has_seat: false,
        human_operator: true,
        advisory: false,
        reserved_id: true,
        reports_to: &[],
        max_per_group: Some(MAX_GENERALS_PER_GROUP),
        max_privates: None,
        counts_toward_squad_limit: false,
        inherits_platoon_provider: false,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Human operator commanding the army group; one group per session.",
        duties: &[
            "Issue the opening order and set repository modes and providers.",
            "Approve explicit grants and settle unresolved decisions escalated by the colonel.",
            "Answer direct questions in place and authorize group closure.",
        ],
        eligible_commands: &[
            "group", "status", "roster", "unit", "rank", "duty", "mail", "watch", "grant", "house",
            "rule", "request",
        ],
    },
    RankDefinition {
        name: "colonel",
        rank: Rank::Colonel,
        short_form: Some("colonel"),
        echelon: Some(4),
        commands_unit: Some("battalion"),
        has_seat: true,
        human_operator: false,
        advisory: false,
        reserved_id: false,
        reports_to: &["general"],
        max_per_group: Some(MAX_COLONELS_PER_GROUP),
        max_privates: None,
        counts_toward_squad_limit: false,
        inherits_platoon_provider: false,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Runs the group's sole battalion and administers the group \
                  on the general's behalf.",
        duties: &[
            "Open one group, validate and apply plans, and staff authorized seats.",
            "Manage structural changes: add or dissolve companies, reinforce platoons, and move platoons.",
            "Act as the sole seat that brings new unresolved decisions to the general.",
        ],
        eligible_commands: &[
            "group", "status", "roster", "unit", "rank", "duty", "mail", "watch", "grant", "house",
            "rule", "request",
        ],
    },
    RankDefinition {
        name: "major",
        rank: Rank::Major,
        short_form: Some("maj"),
        echelon: None,
        commands_unit: None,
        has_seat: true,
        human_operator: false,
        advisory: true,
        reserved_id: false,
        reports_to: &["colonel"],
        max_per_group: None,
        max_privates: None,
        counts_toward_squad_limit: false,
        inherits_platoon_provider: false,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Advises the colonel on a subject without operational command.",
        duties: &[
            "Advise the colonel on the assigned subject; several majors may serve concurrently.",
            "Report directly to the colonel without exercising operational command over units.",
            "Provide recorded advice on requests without taking over decision ownership.",
        ],
        eligible_commands: &[
            "status", "roster", "unit", "rank", "duty", "mail", "rule", "request",
        ],
    },
    RankDefinition {
        name: "captain",
        rank: Rank::Captain,
        short_form: Some("capt"),
        echelon: Some(3),
        commands_unit: Some("company"),
        has_seat: true,
        human_operator: false,
        advisory: false,
        reserved_id: false,
        reports_to: &["colonel"],
        max_per_group: None,
        max_privates: None,
        counts_toward_squad_limit: false,
        inherits_platoon_provider: false,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Optional company commander coordinating one to five platoons across providers.",
        duties: &[
            "Coordinate one to five member platoons with a concrete coordination duty.",
            "Consolidate shared issues across member platoons and escalate unresolved decisions to the colonel.",
            "Settle only decisions covered by an explicitly checked grant.",
        ],
        eligible_commands: &[
            "status", "roster", "unit", "rank", "duty", "mail", "watch", "grant", "rule", "request",
        ],
    },
    RankDefinition {
        name: "lieutenant",
        rank: Rank::Lieutenant,
        short_form: Some("lt"),
        echelon: Some(2),
        commands_unit: Some("platoon"),
        has_seat: true,
        human_operator: false,
        advisory: false,
        reserved_id: false,
        reports_to: &["captain", "colonel"],
        max_per_group: None,
        max_privates: None,
        counts_toward_squad_limit: false,
        inherits_platoon_provider: true,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Commands one repository platoon on one provider family \
                  and owns repository health.",
        duties: &[
            "Own repository health, watches, base branch, holds, and reviews for one repository.",
            "Direct squads in attack mode or supervise automation and exceptions in defend mode.",
            "Represent the platoon up the chain to the captain if present, otherwise the colonel.",
        ],
        eligible_commands: &[
            "status", "roster", "unit", "rank", "duty", "mail", "watch", "grant", "rule", "request",
        ],
    },
    RankDefinition {
        name: "sergeant",
        rank: Rank::Sergeant,
        short_form: Some("sgt"),
        echelon: Some(1),
        commands_unit: Some("squad"),
        has_seat: true,
        human_operator: false,
        advisory: false,
        reserved_id: false,
        reports_to: &["lieutenant"],
        max_per_group: None,
        max_privates: Some(SQUAD_MAX_PRIVATES),
        counts_toward_squad_limit: true,
        inherits_platoon_provider: true,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Commands one squad on a feature or worktree and directs \
                  up to two concurrent privates.",
        duties: &[
            "Implement claimed work for one feature or worktree and report to the lieutenant.",
            "Direct at most two concurrent same-family private subagents within the three-member squad limit.",
            "Verify private results, remain accountable for write scope, and work alone if the host cannot enforce scope.",
        ],
        eligible_commands: &[
            "status", "roster", "unit", "rank", "duty", "mail", "rule", "request",
        ],
    },
    RankDefinition {
        name: "private",
        rank: Rank::Private,
        short_form: None,
        echelon: None,
        commands_unit: None,
        has_seat: false,
        human_operator: false,
        advisory: false,
        reserved_id: false,
        reports_to: &["sergeant"],
        max_per_group: None,
        max_privates: None,
        counts_toward_squad_limit: true,
        inherits_platoon_provider: true,
        grants_authority: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        summary: "Temporary subagent helper working under a sergeant without a Formation seat.",
        duties: &[
            "Execute bounded helper work scoped by the sergeant within the platoon's provider family.",
            "Report directly to the sergeant and count toward the three-member squad limit.",
            "Hold no Formation seat, mailbox, grant, or independent assignment.",
        ],
        eligible_commands: &[],
    },
];

/// Built-in platoon-command unit definitions from echelon 5 down to echelon 1.
pub const UNITS: &[UnitDefinition] = &[
    UnitDefinition {
        name: "army-group",
        kind: UnitKind::ArmyGroup,
        echelon: 5,
        commander: "general",
        optional: false,
        reserved_id: true,
        allowed_parents: &[],
        child_units: &["battalion"],
        modes: &[],
        max_per_group: Some(MAX_ARMY_GROUPS_PER_GROUP),
        min_platoons: None,
        max_platoons: None,
        max_members: None,
        max_privates: None,
        unique_repo: false,
        may_mix_providers: true,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        scope: "Human operator, one group per session.",
        notes: &[
            "The general is the human operator and holds no agent seat.",
            "Every group contains one battalion.",
        ],
    },
    UnitDefinition {
        name: "battalion",
        kind: UnitKind::Battalion,
        echelon: 4,
        commander: "colonel",
        optional: false,
        reserved_id: true,
        allowed_parents: &["army-group"],
        child_units: &["company", "platoon"],
        modes: &[],
        max_per_group: Some(BATTALIONS_PER_GROUP),
        min_platoons: None,
        max_platoons: None,
        max_members: None,
        max_privates: None,
        unique_repo: false,
        may_mix_providers: true,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        scope: "One per group, companies and independent platoons.",
        notes: &[
            "Six or more independent platoons are valid directly under the battalion; review load at six.",
            "Several advisory majors may report directly to the colonel without operational command.",
        ],
    },
    UnitDefinition {
        name: "company",
        kind: UnitKind::Company,
        echelon: 3,
        commander: "captain",
        optional: true,
        reserved_id: true,
        allowed_parents: &["battalion"],
        child_units: &["platoon"],
        modes: &[],
        max_per_group: None,
        min_platoons: Some(COMPANY_MIN_PLATOONS),
        max_platoons: Some(COMPANY_MAX_PLATOONS),
        max_members: None,
        max_privates: None,
        unique_repo: false,
        may_mix_providers: true,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        scope: "Optional, one to five platoons, may mix providers.",
        notes: &[
            "A company holds at least one and at most five platoons; a sixth company platoon is refused.",
            "Member platoons under one company may use different provider families.",
        ],
    },
    UnitDefinition {
        name: "platoon",
        kind: UnitKind::Platoon,
        echelon: 2,
        commander: "lieutenant",
        optional: false,
        reserved_id: true,
        allowed_parents: &["battalion", "company"],
        child_units: &["squad"],
        modes: &[PlatoonMode::Attack.as_str(), PlatoonMode::Defend.as_str()],
        max_per_group: None,
        min_platoons: None,
        max_platoons: None,
        max_members: None,
        max_privates: None,
        unique_repo: true,
        may_mix_providers: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        scope: "One repository, one provider family, zero or more squads.",
        notes: &[
            "Each repository is owned by at most one platoon per group.",
            "Attack mode expands an initial squad when none are listed; defend mode starts with the lieutenant alone.",
            "All squads and private subagents within a platoon must share its provider family.",
        ],
    },
    UnitDefinition {
        name: "squad",
        kind: UnitKind::Squad,
        echelon: 1,
        commander: "sergeant",
        optional: true,
        reserved_id: true,
        allowed_parents: &["platoon"],
        child_units: &[],
        modes: &[],
        max_per_group: None,
        min_platoons: None,
        max_platoons: None,
        max_members: Some(SQUAD_MAX_MEMBERS),
        max_privates: Some(SQUAD_MAX_PRIVATES),
        unique_repo: false,
        may_mix_providers: false,
        grants_routes: false,
        model_policy: MODEL_POLICY,
        scope: "One feature or worktree, up to three members including the sergeant.",
        notes: &[
            "A sergeant directs at most two concurrent same-family private subagents.",
            "Privates count toward the three-member squad limit without adding Formation seats.",
        ],
    },
];

/// Reserved unit and operator identifiers that cannot be assigned to unit instances or seats.
pub const RESERVED_IDS: &[&str] = &[
    ADMIRAL,
    GENERAL,
    AIDE,
    "army-group",
    "battalion",
    "company",
    "platoon",
    "squad",
];

/// Public definition of one platoon-command rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RankDefinition {
    /// Full wire name of the rank.
    pub name: &'static str,
    /// Typed rank variant backing this entry.
    #[serde(skip)]
    pub rank: Rank,
    /// Short form used in agent seat IDs, or `None` when the rank holds no seat.
    pub short_form: Option<&'static str>,
    /// Echelon commanded by this rank, if any.
    pub echelon: Option<u8>,
    /// Unit kind commanded by this rank, if any.
    pub commands_unit: Option<&'static str>,
    /// Whether this rank holds a Formation agent seat.
    pub has_seat: bool,
    /// Whether this rank represents the human operator.
    pub human_operator: bool,
    /// Whether this rank is advisory with no operational command.
    pub advisory: bool,
    /// Whether the rank's name is reserved as an operator identity.
    pub reserved_id: bool,
    /// Direct reporting targets in priority order.
    pub reports_to: &'static [&'static str],
    /// Maximum instances of this rank in one group, if capped.
    pub max_per_group: Option<usize>,
    /// Maximum concurrent private subagents directed by this rank, if applicable.
    pub max_privates: Option<usize>,
    /// Whether this rank counts toward a squad's three-member limit.
    pub counts_toward_squad_limit: bool,
    /// Whether this rank is bound to its platoon's single provider family.
    pub inherits_platoon_provider: bool,
    /// Whether holding this rank alone grants permissions (always `false`).
    pub grants_authority: bool,
    /// Whether offline definitions or checks grant routes (always `false`).
    pub grants_routes: bool,
    /// Where staffing model preferences live (`"external"`).
    pub model_policy: &'static str,
    /// One-sentence summary of the rank.
    pub summary: &'static str,
    /// Standing duties for the rank.
    pub duties: &'static [&'static str],
    /// Commands eligible for this rank under normal operations.
    pub eligible_commands: &'static [&'static str],
}

/// Public definition of one platoon-command unit kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct UnitDefinition {
    /// Reserved wire name of the unit kind.
    pub name: &'static str,
    /// Typed unit kind variant backing this entry.
    #[serde(skip)]
    pub kind: UnitKind,
    /// Echelon number (5 highest down to 1 lowest).
    pub echelon: u8,
    /// Full rank name of the unit's commander.
    pub commander: &'static str,
    /// Whether a group may omit this unit kind.
    pub optional: bool,
    /// Whether this unit kind's name is reserved for definitions.
    pub reserved_id: bool,
    /// Unit kinds allowed as this unit's direct parent.
    pub allowed_parents: &'static [&'static str],
    /// Unit kinds allowed as direct children of this unit.
    pub child_units: &'static [&'static str],
    /// Supported execution modes for this unit kind, if any.
    pub modes: &'static [&'static str],
    /// Maximum instances of this unit kind per group, if capped.
    pub max_per_group: Option<usize>,
    /// Minimum member platoons required in this unit, if applicable.
    pub min_platoons: Option<usize>,
    /// Maximum member platoons allowed in this unit, if capped.
    pub max_platoons: Option<usize>,
    /// Maximum total members in this unit including its commander, if capped.
    pub max_members: Option<usize>,
    /// Maximum concurrent private subagents in this unit, if capped.
    pub max_privates: Option<usize>,
    /// Whether each instance of this unit must own a unique repository.
    pub unique_repo: bool,
    /// Whether members or child units may span multiple provider families.
    pub may_mix_providers: bool,
    /// Whether offline definitions or checks grant routes (always `false`).
    pub grants_routes: bool,
    /// Where staffing model preferences live (`"external"`).
    pub model_policy: &'static str,
    /// Concise scope and limit description.
    pub scope: &'static str,
    /// Additional normative rules for this unit kind.
    pub notes: &'static [&'static str],
}

/// Behavioral rule generation selected by a stored group's format version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GroupVersion {
    /// Pre-group legacy room (implicit format version 1).
    #[default]
    Legacy,
    /// Platoon-command versioned group (format version 2 and later).
    Platoon,
}

impl GroupVersion {
    /// Classify a stored group format version into legacy room vs platoon-command rules.
    #[must_use]
    pub(crate) const fn from_format(version: u32) -> Self {
        if version >= GROUP_FORMAT_VERSION {
            Self::Platoon
        } else {
            Self::Legacy
        }
    }

    /// Classify a store's detected format into legacy room vs platoon-command rules.
    #[must_use]
    pub(crate) fn from_store_format(format: &StoreFormat) -> Self {
        match format {
            StoreFormat::LegacyRoom { .. } => Self::Legacy,
            StoreFormat::VersionedGroup(record) => Self::from_format(record.format_version),
        }
    }

    /// Classify an optional versioned group record inside a write transaction.
    #[must_use]
    pub(crate) fn from_record(record: Option<&formation_store::contract::GroupRecord>) -> Self {
        match record {
            Some(record) => Self::from_format(record.format_version),
            None => Self::Legacy,
        }
    }

    /// Operator identity wire name for this group version (`admiral` in v1, `general` in v2).
    #[must_use]
    pub(crate) const fn operator(self) -> &'static str {
        match self {
            Self::Legacy => ADMIRAL,
            Self::Platoon => GENERAL,
        }
    }

    /// Whether this group uses platoon-command rules (format version 2+).
    #[must_use]
    pub(crate) const fn is_platoon(self) -> bool {
        matches!(self, Self::Platoon)
    }

    /// Whether `name` is a seat-holding rank in this group version.
    ///
    /// In platoon command this admits `colonel`, `major`, `captain`, `lieutenant` and `sergeant`
    /// only, excluding `general`, `private`, `aide` and legacy-only roles.
    #[must_use]
    pub(crate) fn is_seated_rank(self, name: &str) -> bool {
        match self {
            Self::Legacy => Role::from_wire(name).is_some(),
            Self::Platoon => Rank::from_wire(name).is_some_and(|rank| rank_of(rank).has_seat),
        }
    }
}

/// Return every platoon-command rank definition in hierarchy order.
#[must_use]
pub fn ranks() -> &'static [RankDefinition] {
    RANKS
}

/// Look up one rank definition by its exact full wire name.
#[must_use]
pub fn rank(name: &str) -> Option<&'static RankDefinition> {
    RANKS.iter().find(|entry| entry.name == name)
}

/// Return the definition for a typed [`Rank`].
#[must_use]
pub fn rank_of(target: Rank) -> &'static RankDefinition {
    match target {
        Rank::General => &RANKS[0],
        Rank::Colonel => &RANKS[1],
        Rank::Major => &RANKS[2],
        Rank::Captain => &RANKS[3],
        Rank::Lieutenant => &RANKS[4],
        Rank::Sergeant => &RANKS[5],
        Rank::Private => &RANKS[6],
    }
}

/// Comma-separated list of valid full rank names for diagnostics.
#[must_use]
pub fn rank_names_list() -> String {
    RANKS
        .iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Return every platoon-command unit definition from echelon 5 to echelon 1.
#[must_use]
pub fn units() -> &'static [UnitDefinition] {
    UNITS
}

/// Look up one unit definition by its reserved wire name.
#[must_use]
pub fn unit(name: &str) -> Option<&'static UnitDefinition> {
    UNITS.iter().find(|entry| entry.name == name)
}

/// Return the definition for a typed [`UnitKind`].
#[must_use]
pub fn unit_of(kind: UnitKind) -> &'static UnitDefinition {
    match kind {
        UnitKind::ArmyGroup => &UNITS[0],
        UnitKind::Battalion => &UNITS[1],
        UnitKind::Company => &UNITS[2],
        UnitKind::Platoon => &UNITS[3],
        UnitKind::Squad => &UNITS[4],
    }
}

/// Comma-separated list of reserved unit kind names for diagnostics.
#[must_use]
pub fn unit_names_list() -> String {
    UNITS
        .iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether `id` is reserved for an operator identity, removed rank, or unit kind definition.
#[must_use]
pub fn is_reserved_id(id: &str) -> bool {
    RESERVED_IDS.contains(&id)
}

/// Typed unit kinds allowed as direct parents of `kind`, derived from the shared unit catalog.
#[must_use]
pub fn allowed_parent_kinds(kind: UnitKind) -> &'static [UnitKind] {
    match kind {
        UnitKind::ArmyGroup => &[],
        UnitKind::Battalion => &[UnitKind::ArmyGroup],
        UnitKind::Company => &[UnitKind::Battalion],
        UnitKind::Platoon => &[UnitKind::Battalion, UnitKind::Company],
        UnitKind::Squad => &[UnitKind::Platoon],
    }
}

/// Typed commander rank for `kind`, matching [`unit_of`].
#[must_use]
pub fn commander_rank(kind: UnitKind) -> Rank {
    match kind {
        UnitKind::ArmyGroup => Rank::General,
        UnitKind::Battalion => Rank::Colonel,
        UnitKind::Company => Rank::Captain,
        UnitKind::Platoon => Rank::Lieutenant,
        UnitKind::Squad => Rank::Sergeant,
    }
}
