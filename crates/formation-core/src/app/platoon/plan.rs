//! Pure offline validation and expansion of platoon-command plans.
//!
//! Validation uses the shared rank and unit catalog, checks tree structure and provider-family
//! constraints without hardcoding model rankings, and grants no routes or authority.

use formation_store::contract;
use formation_store::contract::roster::{
    GENERAL, PLATOON_PLAN_VERSION, PlanUnit, PlatoonMode, PlatoonPlan, Rank, UnitKind,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use thiserror::Error;

use super::catalog;

/// Expanded, validated platoon plan. Offline validation grants no routes or authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExpandedPlan {
    /// Plan wire format version.
    pub version: u32,
    /// Group identifier, if supplied.
    pub group: Option<String>,
    /// Human operator count (always one general).
    pub human_general: usize,
    /// Total expanded agent seats (excludes the human general and private subagents).
    pub agent_seats: usize,
    /// Total concurrent private subagents across all squads (none hold Formation seats).
    pub privates: usize,
    /// Offline checks never grant routes (always `false`).
    pub routes_granted: bool,
    /// Expanded agent seat counts by rank name.
    pub rank_counts: BTreeMap<String, usize>,
    /// Expanded unit counts by unit kind name.
    pub unit_counts: BTreeMap<String, usize>,
    /// Validated units, including auto-expanded initial attack squads.
    pub units: Vec<ExpandedUnit>,
    /// Validated agent seats in deterministic hierarchy order.
    pub seats: Vec<ExpandedSeat>,
}

/// One validated unit node in an [`ExpandedPlan`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExpandedUnit {
    /// Unit identifier.
    pub id: String,
    /// Unit kind.
    pub kind: UnitKind,
    /// Parent unit identifier, if any.
    pub parent: Option<String>,
    /// Commander agent seat ID, or `None` for the human-commanded army group.
    pub commander_seat: Option<String>,
    /// Commander rank from the shared catalog.
    pub commander_rank: Rank,
    /// Repository owned by a platoon.
    pub repo: Option<String>,
    /// Effective provider family for a platoon or squad.
    pub provider: Option<String>,
    /// Platoon mode.
    pub mode: Option<PlatoonMode>,
    /// Total member count for this unit (for a squad, sergeant plus privates).
    pub members: usize,
    /// Concurrent private subagents under a squad (each has `has_seat == false`).
    pub privates: Vec<ExpandedPrivate>,
    /// Whether this unit was auto-expanded (initial squad of an attack platoon).
    pub implicit: bool,
}

/// One validated private subagent counted toward squad capacity without a Formation seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExpandedPrivate {
    /// Helper identifier.
    pub id: String,
    /// Owning squad identifier.
    pub squad: String,
    /// Enclosing platoon identifier.
    pub platoon: String,
    /// Sergeant seat this private reports to.
    pub reports_to: String,
    /// Effective provider family (must match the enclosing platoon).
    pub provider: String,
    /// Optional external model policy name.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
    /// Privates never hold a Formation seat (always `false`).
    pub has_seat: bool,
}

/// One expanded agent seat in an [`ExpandedPlan`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExpandedSeat {
    /// Unique agent seat identifier.
    pub name: String,
    /// Seat rank (never `general`, `private`, or `aide`).
    pub rank: Rank,
    /// Commanded unit identifier, or `None` for an advisory major.
    pub unit: Option<String>,
    /// Advisory subject for a major.
    pub subject: Option<String>,
    /// Whether this seat is advisory with no operational command.
    pub advisory: bool,
    /// Repository covered by this seat, if in a platoon or squad.
    pub repo: Option<String>,
    /// Effective provider family, if set.
    pub provider: Option<String>,
    /// Direct reporting target (seat ID, or `general` for the colonel).
    pub reports_to: String,
    /// Optional external model policy name.
    pub model: Option<String>,
    /// Optional external effort policy string.
    pub effort: Option<String>,
}

/// Validation failure for a platoon plan.
#[derive(Debug, Error)]
pub enum PlanError {
    /// Malformed plan JSON or unknown rank/unit/field.
    #[error("invalid platoon plan JSON: {0}")]
    Decode(#[from] formation_store::DecodeError),
    /// Unsupported plan wire format version.
    #[error("unsupported platoon plan version {0}; expected version {PLATOON_PLAN_VERSION}")]
    UnsupportedVersion(u32),
    /// Identifier contains invalid characters or is empty.
    #[error(
        "invalid {kind} id {id:?} (use 1-{max} ASCII letters, digits, hyphens or underscores)",
        max = contract::MAX_IDENTIFIER_LEN
    )]
    InvalidIdentifier {
        /// Kind of identifier (`group`, `unit`, `advisor`, `seat`, `private`).
        kind: &'static str,
        /// The rejected identifier.
        id: String,
    },
    /// Identifier exceeds the byte bound.
    #[error(
        "{kind} id {id:?} is longer than {max} bytes; shorten it to {max} bytes or fewer",
        max = contract::MAX_IDENTIFIER_LEN
    )]
    IdentifierTooLong {
        /// Kind of identifier.
        kind: &'static str,
        /// The rejected identifier.
        id: String,
    },
    /// Identifier uses a reserved unit kind, operator, or removed rank name.
    #[error("{kind} id {id:?} is reserved and cannot be used for a planned instance")]
    ReservedId {
        /// Kind of identifier.
        kind: &'static str,
        /// The reserved identifier.
        id: String,
    },
    /// Duplicate identifier across units, advisors, privates, or seats.
    #[error("duplicate {kind} id {id:?}; identifiers must be unique")]
    DuplicateId {
        /// Kind of identifier.
        kind: &'static str,
        /// The repeated identifier.
        id: String,
    },
    /// Unit parent names an unknown unit.
    #[error("unit {unit:?} names unknown parent {parent:?}")]
    UnknownParent {
        /// Child unit ID.
        unit: String,
        /// Unknown parent ID.
        parent: String,
    },
    /// Unit parent links form a cycle.
    #[error("unit parent chain forms a cycle involving {unit:?}")]
    ParentCycle {
        /// One unit participating in the cycle.
        unit: String,
    },
    /// Unit parent kind is forbidden by the unit hierarchy catalog.
    #[error(
        "unit {unit:?} ({kind}) has invalid parent {parent:?} ({parent_kind})",
        kind = kind.as_str(),
        parent_kind = parent_kind.map_or("none", |value| value.as_str())
    )]
    InvalidParent {
        /// Child unit ID.
        unit: String,
        /// Child unit kind.
        kind: UnitKind,
        /// Declared parent ID, if any.
        parent: Option<String>,
        /// Parent unit kind, if any.
        parent_kind: Option<UnitKind>,
    },
    /// More than one army group unit declared.
    #[error("expected at most 1 army-group unit, found {0}")]
    ArmyGroupCount(usize),
    /// Plan must declare exactly one battalion.
    #[error("expected exactly 1 battalion unit, found {0}")]
    BattalionCount(usize),
    /// Plan `group` and explicit `army-group` unit ID disagree.
    #[error("plan group {group:?} does not match army-group unit id {army_group:?}")]
    GroupMismatch {
        /// Top-level plan group ID.
        group: String,
        /// Explicit army-group unit ID.
        army_group: String,
    },
    /// Advisor declared a rank other than `major`.
    #[error("advisor {advisor:?} must have rank `major`, found `{}`", rank.as_str())]
    InvalidAdvisorRank {
        /// Advisor ID.
        advisor: String,
        /// Rejected rank.
        rank: Rank,
    },
    /// Advisor declared a parent other than the battalion.
    #[error("advisor {advisor:?} must report to the battalion, not {parent:?}")]
    InvalidAdvisorParent {
        /// Advisor ID.
        advisor: String,
        /// Rejected parent ID.
        parent: String,
    },
    /// Company has too few or too many platoons.
    #[error("company {company:?} has {count} platoons; expected between {min} and {max}")]
    CompanyPlatoonCount {
        /// Company unit ID.
        company: String,
        /// Platoon count found.
        count: usize,
        /// Minimum allowed platoons.
        min: usize,
        /// Maximum allowed platoons.
        max: usize,
    },
    /// Platoon omitted its required repository name.
    #[error("platoon {platoon:?} requires a repository (`repo`)")]
    MissingRepo {
        /// Platoon unit ID.
        platoon: String,
    },
    /// Platoon repository name is empty, multi-line, or contains whitespace.
    #[error("platoon {platoon:?} has invalid repository name {repo:?}")]
    InvalidRepo {
        /// Platoon unit ID.
        platoon: String,
        /// Rejected repository name.
        repo: String,
    },
    /// Two platoons claim the same repository.
    #[error("repository {repo:?} is assigned to both platoon {first:?} and platoon {second:?}")]
    DuplicateRepo {
        /// Repeated repository name.
        repo: String,
        /// First platoon claiming the repo.
        first: String,
        /// Second platoon claiming the repo.
        second: String,
    },
    /// Platoon omitted its required provider family.
    #[error("platoon {platoon:?} requires a provider family (`provider`)")]
    MissingProvider {
        /// Platoon unit ID.
        platoon: String,
    },
    /// Provider family identifier is invalid.
    #[error(
        "{owner:?} has invalid provider family {provider:?} (use lowercase ASCII letters, digits, hyphens or underscores)"
    )]
    InvalidProvider {
        /// Unit, advisor, or private ID.
        owner: String,
        /// Rejected provider family.
        provider: String,
    },
    /// Squad or private mixes provider families inside one platoon.
    #[error(
        "platoon {platoon:?} uses provider family {expected:?}, so member {member:?} cannot use {actual:?}"
    )]
    MixedPlatoonProvider {
        /// Enclosing platoon ID.
        platoon: String,
        /// Platoon's provider family.
        expected: String,
        /// Conflicting squad or private ID.
        member: String,
        /// Conflicting provider family.
        actual: String,
    },
    /// Platoon omitted its required execution mode.
    #[error("platoon {platoon:?} requires a mode (`attack` or `defend`)")]
    MissingMode {
        /// Platoon unit ID.
        platoon: String,
    },
    /// Squad exceeds the maximum concurrent private helpers.
    #[error("squad {squad:?} has {count} privates; at most {max} concurrent privates are allowed")]
    TooManyPrivates {
        /// Squad unit ID.
        squad: String,
        /// Count of privates declared.
        count: usize,
        /// Maximum allowed privates (2).
        max: usize,
    },
    /// Unit supplied a field that does not apply to its kind.
    #[error("unit {unit:?} ({}) does not accept field `{field}`", kind.as_str())]
    UnexpectedField {
        /// Unit ID.
        unit: String,
        /// Unit kind.
        kind: UnitKind,
        /// Disallowed field name.
        field: &'static str,
    },
    /// Text field is empty or contains control characters.
    #[error("{owner:?} field `{field}` must be non-empty single-line text")]
    InvalidText {
        /// Owning unit, advisor, or private ID.
        owner: String,
        /// Field name.
        field: &'static str,
    },
}

impl PlanError {
    /// Stable machine-readable error code for CLI diagnostics.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownParent { .. } => "unknown_parent",
            Self::ParentCycle { .. } => "roster_cycle",
            Self::InvalidParent { .. } | Self::InvalidAdvisorParent { .. } => "invalid_parent",
            Self::ReservedId { .. } => "reserved_id",
            Self::DuplicateRepo { .. } => "duplicate_repo",
            Self::MixedPlatoonProvider { .. } => "mixed_platoon_provider",
            Self::TooManyPrivates { .. } => "squad_member_limit",
            Self::CompanyPlatoonCount { .. } => "company_platoon_limit",
            Self::Decode(_)
            | Self::UnsupportedVersion(_)
            | Self::InvalidIdentifier { .. }
            | Self::IdentifierTooLong { .. }
            | Self::DuplicateId { .. }
            | Self::ArmyGroupCount(_)
            | Self::BattalionCount(_)
            | Self::GroupMismatch { .. }
            | Self::InvalidAdvisorRank { .. }
            | Self::MissingRepo { .. }
            | Self::InvalidRepo { .. }
            | Self::MissingProvider { .. }
            | Self::InvalidProvider { .. }
            | Self::MissingMode { .. }
            | Self::UnexpectedField { .. }
            | Self::InvalidText { .. } => "invalid_plan",
        }
    }
}

/// Decode a JSON platoon plan document.
///
/// # Errors
/// Returns [`PlanError::Decode`] when the input is malformed or uses unknown fields/ranks/units.
pub fn decode_plan(bytes: &[u8]) -> Result<PlatoonPlan, PlanError> {
    formation_store::contract::roster::decode_plan(bytes).map_err(PlanError::Decode)
}

/// Validate a platoon plan against the shared rank/unit catalog and expand its planned seats.
///
/// Validation is pure and offline: it opens no store, reads no environment, hardcodes no model
/// rankings, and grants no routes or authority.
///
/// # Errors
/// Returns a [`PlanError`] naming the first violated structural, uniqueness, cardinality, or
/// provider-family invariant.
pub fn validate_plan(plan: &PlatoonPlan) -> Result<ExpandedPlan, PlanError> {
    if plan.version != PLATOON_PLAN_VERSION {
        return Err(PlanError::UnsupportedVersion(plan.version));
    }
    if let Some(group) = plan.group.as_deref() {
        validate_id("group", group)?;
    }

    let unit_map = index_and_check_units(&plan.units)?;
    let army_group = check_army_group(plan.group.as_deref(), &plan.units)?;
    let battalion = check_battalion(&plan.units)?;

    check_parent_graph(&plan.units, &unit_map)?;
    check_company_limits(&plan.units)?;
    let platoon_providers = check_platoons(&plan.units)?;
    check_squads(plan, &platoon_providers)?;
    check_advisors(plan, &unit_map, battalion)?;

    expand(plan, army_group, battalion, &platoon_providers)
}

fn index_and_check_units(units: &[PlanUnit]) -> Result<HashMap<&str, &PlanUnit>, PlanError> {
    let mut map = HashMap::with_capacity(units.len());
    for unit in units {
        validate_id("unit", &unit.id)?;
        if map.insert(unit.id.as_str(), unit).is_some() {
            return Err(PlanError::DuplicateId {
                kind: "unit",
                id: unit.id.clone(),
            });
        }
        check_unit_fields(unit)?;
    }
    Ok(map)
}

fn check_unit_fields(unit: &PlanUnit) -> Result<(), PlanError> {
    match unit.kind {
        UnitKind::ArmyGroup => {
            for (present, field) in [
                (unit.repo.is_some(), "repo"),
                (unit.provider.is_some(), "provider"),
                (unit.mode.is_some(), "mode"),
                (unit.seat.is_some(), "seat"),
                (unit.model.is_some(), "model"),
                (unit.effort.is_some(), "effort"),
                (!unit.privates.is_empty(), "privates"),
            ] {
                if present {
                    return Err(PlanError::UnexpectedField {
                        unit: unit.id.clone(),
                        kind: unit.kind,
                        field,
                    });
                }
            }
        }
        UnitKind::Battalion | UnitKind::Company => {
            for (present, field) in [
                (unit.repo.is_some(), "repo"),
                (unit.mode.is_some(), "mode"),
                (!unit.privates.is_empty(), "privates"),
            ] {
                if present {
                    return Err(PlanError::UnexpectedField {
                        unit: unit.id.clone(),
                        kind: unit.kind,
                        field,
                    });
                }
            }
        }
        UnitKind::Platoon => {
            if !unit.privates.is_empty() {
                return Err(PlanError::UnexpectedField {
                    unit: unit.id.clone(),
                    kind: unit.kind,
                    field: "privates",
                });
            }
        }
        UnitKind::Squad => {
            for (present, field) in [(unit.repo.is_some(), "repo"), (unit.mode.is_some(), "mode")] {
                if present {
                    return Err(PlanError::UnexpectedField {
                        unit: unit.id.clone(),
                        kind: unit.kind,
                        field,
                    });
                }
            }
        }
    }
    if let Some(seat) = unit.seat.as_deref() {
        validate_id("seat", seat)?;
    }
    if let Some(provider) = unit.provider.as_deref() {
        validate_provider(&unit.id, provider)?;
    }
    validate_optional_text(&unit.id, "model", unit.model.as_deref())?;
    validate_optional_text(&unit.id, "effort", unit.effort.as_deref())?;
    Ok(())
}

fn check_army_group<'a>(
    group: Option<&str>,
    units: &'a [PlanUnit],
) -> Result<Option<&'a PlanUnit>, PlanError> {
    let groups: Vec<_> = units
        .iter()
        .filter(|unit| unit.kind == UnitKind::ArmyGroup)
        .collect();
    let max_groups = catalog::unit_of(UnitKind::ArmyGroup)
        .max_per_group
        .unwrap_or(catalog::MAX_ARMY_GROUPS_PER_GROUP);
    if groups.len() > max_groups {
        return Err(PlanError::ArmyGroupCount(groups.len()));
    }
    let army_group = groups.first().copied();
    if let (Some(group_id), Some(unit)) = (group, army_group)
        && group_id != unit.id
    {
        return Err(PlanError::GroupMismatch {
            group: group_id.to_owned(),
            army_group: unit.id.clone(),
        });
    }
    Ok(army_group)
}

fn check_battalion(units: &[PlanUnit]) -> Result<&PlanUnit, PlanError> {
    let battalions: Vec<_> = units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Battalion)
        .collect();
    let required = catalog::unit_of(UnitKind::Battalion)
        .max_per_group
        .unwrap_or(catalog::BATTALIONS_PER_GROUP);
    if battalions.len() != required {
        return Err(PlanError::BattalionCount(battalions.len()));
    }
    Ok(battalions[0])
}

fn check_parent_graph(
    units: &[PlanUnit],
    unit_map: &HashMap<&str, &PlanUnit>,
) -> Result<(), PlanError> {
    for unit in units {
        if let Some(parent) = unit.parent.as_deref()
            && !unit_map.contains_key(parent)
        {
            return Err(PlanError::UnknownParent {
                unit: unit.id.clone(),
                parent: parent.to_owned(),
            });
        }
    }
    let mut complete = HashSet::new();
    for unit in units {
        let mut visited = HashSet::new();
        let mut current = unit.id.as_str();
        while !complete.contains(current) {
            if !visited.insert(current) {
                return Err(PlanError::ParentCycle {
                    unit: current.to_owned(),
                });
            }
            match unit_map[current].parent.as_deref() {
                Some(parent) => current = parent,
                None => break,
            }
        }
        complete.extend(visited);
    }
    for unit in units {
        let allowed = catalog::allowed_parent_kinds(unit.kind);
        match (unit.kind, unit.parent.as_deref()) {
            (UnitKind::ArmyGroup, None) => {}
            (UnitKind::ArmyGroup, Some(parent)) => {
                return Err(PlanError::InvalidParent {
                    unit: unit.id.clone(),
                    kind: unit.kind,
                    parent: Some(parent.to_owned()),
                    parent_kind: Some(unit_map[parent].kind),
                });
            }
            (UnitKind::Battalion, None) => {}
            (UnitKind::Battalion, Some(parent)) => {
                let parent_kind = unit_map[parent].kind;
                if !allowed.contains(&parent_kind) {
                    return Err(PlanError::InvalidParent {
                        unit: unit.id.clone(),
                        kind: unit.kind,
                        parent: Some(parent.to_owned()),
                        parent_kind: Some(parent_kind),
                    });
                }
            }
            (UnitKind::Company | UnitKind::Platoon | UnitKind::Squad, None) => {
                return Err(PlanError::InvalidParent {
                    unit: unit.id.clone(),
                    kind: unit.kind,
                    parent: None,
                    parent_kind: None,
                });
            }
            (UnitKind::Company | UnitKind::Platoon | UnitKind::Squad, Some(parent)) => {
                let parent_kind = unit_map[parent].kind;
                if !allowed.contains(&parent_kind) {
                    return Err(PlanError::InvalidParent {
                        unit: unit.id.clone(),
                        kind: unit.kind,
                        parent: Some(parent.to_owned()),
                        parent_kind: Some(parent_kind),
                    });
                }
            }
        }
    }
    Ok(())
}

fn check_company_limits(units: &[PlanUnit]) -> Result<(), PlanError> {
    let company_spec = catalog::unit_of(UnitKind::Company);
    let min = company_spec
        .min_platoons
        .unwrap_or(catalog::COMPANY_MIN_PLATOONS);
    let max = company_spec
        .max_platoons
        .unwrap_or(catalog::COMPANY_MAX_PLATOONS);
    for unit in units.iter().filter(|unit| unit.kind == UnitKind::Company) {
        let count = units
            .iter()
            .filter(|child| {
                child.kind == UnitKind::Platoon && child.parent.as_deref() == Some(unit.id.as_str())
            })
            .count();
        if count < min || count > max {
            return Err(PlanError::CompanyPlatoonCount {
                company: unit.id.clone(),
                count,
                min,
                max,
            });
        }
    }
    Ok(())
}

fn check_platoons(units: &[PlanUnit]) -> Result<HashMap<&str, &str>, PlanError> {
    let platoon_spec = catalog::unit_of(UnitKind::Platoon);
    let mut repos: HashMap<&str, &str> = HashMap::new();
    let mut providers: HashMap<&str, &str> = HashMap::new();
    for unit in units.iter().filter(|unit| unit.kind == UnitKind::Platoon) {
        let repo = unit.repo.as_deref().ok_or_else(|| PlanError::MissingRepo {
            platoon: unit.id.clone(),
        })?;
        if repo.is_empty()
            || repo.chars().any(char::is_control)
            || repo.chars().any(char::is_whitespace)
        {
            return Err(PlanError::InvalidRepo {
                platoon: unit.id.clone(),
                repo: repo.to_owned(),
            });
        }
        if platoon_spec.unique_repo
            && let Some(first) = repos.insert(repo, unit.id.as_str())
        {
            return Err(PlanError::DuplicateRepo {
                repo: repo.to_owned(),
                first: first.to_owned(),
                second: unit.id.clone(),
            });
        }
        let provider = unit
            .provider
            .as_deref()
            .ok_or_else(|| PlanError::MissingProvider {
                platoon: unit.id.clone(),
            })?;
        if unit.mode.is_none() {
            return Err(PlanError::MissingMode {
                platoon: unit.id.clone(),
            });
        }
        providers.insert(unit.id.as_str(), provider);
    }
    Ok(providers)
}

fn check_squads(
    plan: &PlatoonPlan,
    platoon_providers: &HashMap<&str, &str>,
) -> Result<(), PlanError> {
    let platoon_spec = catalog::unit_of(UnitKind::Platoon);
    let squad_spec = catalog::unit_of(UnitKind::Squad);
    let max_privates = squad_spec
        .max_privates
        .unwrap_or(catalog::SQUAD_MAX_PRIVATES);
    // Private ids share one namespace across all squads and must not
    // collide with any unit or advisor id.
    let mut seen_privates: HashSet<&str> = plan
        .units
        .iter()
        .map(|unit| unit.id.as_str())
        .chain(plan.advisors.iter().map(|advisor| advisor.id.as_str()))
        .collect();
    for unit in plan
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Squad)
    {
        let platoon_id = unit.parent.as_deref().unwrap_or_default();
        let expected = platoon_providers
            .get(platoon_id)
            .copied()
            .unwrap_or_default();
        if !platoon_spec.may_mix_providers
            && let Some(actual) = unit.provider.as_deref()
            && actual != expected
        {
            return Err(PlanError::MixedPlatoonProvider {
                platoon: platoon_id.to_owned(),
                expected: expected.to_owned(),
                member: unit.id.clone(),
                actual: actual.to_owned(),
            });
        }
        if unit.privates.len() > max_privates {
            return Err(PlanError::TooManyPrivates {
                squad: unit.id.clone(),
                count: unit.privates.len(),
                max: max_privates,
            });
        }
        for helper in &unit.privates {
            validate_id("private", &helper.id)?;
            if !seen_privates.insert(helper.id.as_str()) {
                return Err(PlanError::DuplicateId {
                    kind: "private",
                    id: helper.id.clone(),
                });
            }
            if let Some(actual) = helper.provider.as_deref() {
                validate_provider(&helper.id, actual)?;
                if !platoon_spec.may_mix_providers && actual != expected {
                    return Err(PlanError::MixedPlatoonProvider {
                        platoon: platoon_id.to_owned(),
                        expected: expected.to_owned(),
                        member: helper.id.clone(),
                        actual: actual.to_owned(),
                    });
                }
            }
            validate_optional_text(&helper.id, "model", helper.model.as_deref())?;
            validate_optional_text(&helper.id, "effort", helper.effort.as_deref())?;
        }
    }
    Ok(())
}

fn check_advisors(
    plan: &PlatoonPlan,
    unit_map: &HashMap<&str, &PlanUnit>,
    battalion: &PlanUnit,
) -> Result<(), PlanError> {
    let mut seen = HashSet::new();
    for advisor in &plan.advisors {
        validate_id("advisor", &advisor.id)?;
        if unit_map.contains_key(advisor.id.as_str()) || !seen.insert(advisor.id.as_str()) {
            return Err(PlanError::DuplicateId {
                kind: "advisor",
                id: advisor.id.clone(),
            });
        }
        if advisor.rank != Rank::Major {
            return Err(PlanError::InvalidAdvisorRank {
                advisor: advisor.id.clone(),
                rank: advisor.rank,
            });
        }
        validate_required_text(&advisor.id, "subject", &advisor.subject)?;
        if let Some(parent) = advisor.parent.as_deref()
            && parent != battalion.id
        {
            return Err(PlanError::InvalidAdvisorParent {
                advisor: advisor.id.clone(),
                parent: parent.to_owned(),
            });
        }
        if let Some(seat) = advisor.seat.as_deref() {
            validate_id("seat", seat)?;
        }
        if let Some(provider) = advisor.provider.as_deref() {
            validate_provider(&advisor.id, provider)?;
        }
        validate_optional_text(&advisor.id, "model", advisor.model.as_deref())?;
        validate_optional_text(&advisor.id, "effort", advisor.effort.as_deref())?;
    }
    Ok(())
}

fn expand(
    plan: &PlatoonPlan,
    army_group: Option<&PlanUnit>,
    battalion: &PlanUnit,
    platoon_providers: &HashMap<&str, &str>,
) -> Result<ExpandedPlan, PlanError> {
    let mut units = Vec::new();
    let mut seats = Vec::new();
    let mut used_unit_ids: HashSet<String> =
        plan.units.iter().map(|unit| unit.id.clone()).collect();
    let mut used_seats = HashSet::new();
    let mut total_privates = 0usize;

    if let Some(root) = army_group {
        units.push(ExpandedUnit {
            id: root.id.clone(),
            kind: UnitKind::ArmyGroup,
            parent: None,
            commander_seat: None,
            commander_rank: catalog::commander_rank(UnitKind::ArmyGroup),
            repo: None,
            provider: None,
            mode: None,
            members: 1,
            privates: Vec::new(),
            implicit: false,
        });
    }

    let colonel_seat = battalion
        .seat
        .clone()
        .unwrap_or_else(|| "0-colonel".to_owned());
    register_seat(&mut used_seats, &colonel_seat)?;
    units.push(ExpandedUnit {
        id: battalion.id.clone(),
        kind: UnitKind::Battalion,
        parent: battalion
            .parent
            .clone()
            .or_else(|| army_group.map(|root| root.id.clone())),
        commander_seat: Some(colonel_seat.clone()),
        commander_rank: catalog::commander_rank(UnitKind::Battalion),
        repo: None,
        provider: battalion.provider.clone(),
        mode: None,
        members: 1,
        privates: Vec::new(),
        implicit: false,
    });
    seats.push(ExpandedSeat {
        name: colonel_seat.clone(),
        rank: Rank::Colonel,
        unit: Some(battalion.id.clone()),
        subject: None,
        advisory: false,
        repo: None,
        provider: battalion.provider.clone(),
        reports_to: GENERAL.to_owned(),
        model: battalion.model.clone(),
        effort: battalion.effort.clone(),
    });

    for advisor in &plan.advisors {
        let seat_name = advisor
            .seat
            .clone()
            .unwrap_or_else(|| format!("0-maj-{}", advisor.id));
        register_seat(&mut used_seats, &seat_name)?;
        seats.push(ExpandedSeat {
            name: seat_name,
            rank: Rank::Major,
            unit: None,
            subject: Some(advisor.subject.clone()),
            advisory: true,
            repo: None,
            provider: advisor.provider.clone(),
            reports_to: colonel_seat.clone(),
            model: advisor.model.clone(),
            effort: advisor.effort.clone(),
        });
    }

    let mut company_seats: HashMap<&str, String> = HashMap::new();
    for company in plan
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Company)
    {
        let seat_name = company
            .seat
            .clone()
            .unwrap_or_else(|| format!("{}-capt", company.id));
        register_seat(&mut used_seats, &seat_name)?;
        company_seats.insert(company.id.as_str(), seat_name.clone());
        units.push(ExpandedUnit {
            id: company.id.clone(),
            kind: UnitKind::Company,
            parent: company.parent.clone(),
            commander_seat: Some(seat_name.clone()),
            commander_rank: catalog::commander_rank(UnitKind::Company),
            repo: None,
            provider: company.provider.clone(),
            mode: None,
            members: 1,
            privates: Vec::new(),
            implicit: false,
        });
        seats.push(ExpandedSeat {
            name: seat_name,
            rank: Rank::Captain,
            unit: Some(company.id.clone()),
            subject: None,
            advisory: false,
            repo: None,
            provider: company.provider.clone(),
            reports_to: colonel_seat.clone(),
            model: company.model.clone(),
            effort: company.effort.clone(),
        });
    }

    for platoon in plan
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Platoon)
    {
        let parent_id = platoon.parent.as_deref().unwrap_or(battalion.id.as_str());
        let superior = company_seats
            .get(parent_id)
            .cloned()
            .unwrap_or_else(|| colonel_seat.clone());
        let lt_seat = platoon
            .seat
            .clone()
            .unwrap_or_else(|| format!("{}-lt", platoon.id));
        register_seat(&mut used_seats, &lt_seat)?;
        let provider = platoon_providers
            .get(platoon.id.as_str())
            .copied()
            .unwrap_or_default()
            .to_owned();

        units.push(ExpandedUnit {
            id: platoon.id.clone(),
            kind: UnitKind::Platoon,
            parent: Some(parent_id.to_owned()),
            commander_seat: Some(lt_seat.clone()),
            commander_rank: catalog::commander_rank(UnitKind::Platoon),
            repo: platoon.repo.clone(),
            provider: Some(provider.clone()),
            mode: platoon.mode,
            members: 1,
            privates: Vec::new(),
            implicit: false,
        });
        seats.push(ExpandedSeat {
            name: lt_seat.clone(),
            rank: Rank::Lieutenant,
            unit: Some(platoon.id.clone()),
            subject: None,
            advisory: false,
            repo: platoon.repo.clone(),
            provider: Some(provider.clone()),
            reports_to: superior,
            model: platoon.model.clone(),
            effort: platoon.effort.clone(),
        });

        let explicit_squads: Vec<_> = plan
            .units
            .iter()
            .filter(|unit| {
                unit.kind == UnitKind::Squad && unit.parent.as_deref() == Some(platoon.id.as_str())
            })
            .collect();

        if explicit_squads.is_empty() && platoon.mode == Some(PlatoonMode::Attack) {
            let squad_id = format!("{}-squad-1", platoon.id);
            validate_id("unit", &squad_id)?;
            if !used_unit_ids.insert(squad_id.clone()) {
                return Err(PlanError::DuplicateId {
                    kind: "unit",
                    id: squad_id,
                });
            }
            let sgt_seat = format!("{}-sgt-1", platoon.id);
            register_seat(&mut used_seats, &sgt_seat)?;
            units.push(ExpandedUnit {
                id: squad_id.clone(),
                kind: UnitKind::Squad,
                parent: Some(platoon.id.clone()),
                commander_seat: Some(sgt_seat.clone()),
                commander_rank: catalog::commander_rank(UnitKind::Squad),
                repo: None,
                provider: Some(provider.clone()),
                mode: None,
                members: 1,
                privates: Vec::new(),
                implicit: true,
            });
            seats.push(ExpandedSeat {
                name: sgt_seat,
                rank: Rank::Sergeant,
                unit: Some(squad_id),
                subject: None,
                advisory: false,
                repo: platoon.repo.clone(),
                provider: Some(provider),
                reports_to: lt_seat,
                model: None,
                effort: None,
            });
        } else {
            for (index, squad) in explicit_squads.into_iter().enumerate() {
                let sgt_seat = squad
                    .seat
                    .clone()
                    .unwrap_or_else(|| format!("{}-sgt-{}", platoon.id, index + 1));
                register_seat(&mut used_seats, &sgt_seat)?;
                let expanded_privates: Vec<ExpandedPrivate> = squad
                    .privates
                    .iter()
                    .map(|helper| ExpandedPrivate {
                        id: helper.id.clone(),
                        squad: squad.id.clone(),
                        platoon: platoon.id.clone(),
                        reports_to: sgt_seat.clone(),
                        provider: helper.provider.clone().unwrap_or_else(|| provider.clone()),
                        model: helper.model.clone(),
                        effort: helper.effort.clone(),
                        has_seat: false,
                    })
                    .collect();
                total_privates += expanded_privates.len();
                let members = 1 + expanded_privates.len();
                units.push(ExpandedUnit {
                    id: squad.id.clone(),
                    kind: UnitKind::Squad,
                    parent: Some(platoon.id.clone()),
                    commander_seat: Some(sgt_seat.clone()),
                    commander_rank: catalog::commander_rank(UnitKind::Squad),
                    repo: None,
                    provider: Some(provider.clone()),
                    mode: None,
                    members,
                    privates: expanded_privates,
                    implicit: false,
                });
                seats.push(ExpandedSeat {
                    name: sgt_seat,
                    rank: Rank::Sergeant,
                    unit: Some(squad.id.clone()),
                    subject: None,
                    advisory: false,
                    repo: platoon.repo.clone(),
                    provider: Some(provider.clone()),
                    reports_to: lt_seat.clone(),
                    model: squad.model.clone(),
                    effort: squad.effort.clone(),
                });
            }
        }
    }

    let mut rank_counts: BTreeMap<String, usize> = BTreeMap::new();
    for seat in &seats {
        *rank_counts
            .entry(seat.rank.as_str().to_owned())
            .or_insert(0) += 1;
    }
    let mut unit_counts: BTreeMap<String, usize> = BTreeMap::new();
    for unit in &units {
        *unit_counts
            .entry(unit.kind.as_str().to_owned())
            .or_insert(0) += 1;
    }

    Ok(ExpandedPlan {
        version: plan.version,
        group: plan
            .group
            .clone()
            .or_else(|| army_group.map(|root| root.id.clone())),
        human_general: catalog::MAX_GENERALS_PER_GROUP,
        agent_seats: seats.len(),
        privates: total_privates,
        routes_granted: false,
        rank_counts,
        unit_counts,
        units,
        seats,
    })
}

fn register_seat(used: &mut HashSet<String>, seat: &str) -> Result<(), PlanError> {
    validate_id("seat", seat)?;
    if !used.insert(seat.to_owned()) {
        return Err(PlanError::DuplicateId {
            kind: "seat",
            id: seat.to_owned(),
        });
    }
    Ok(())
}

fn validate_id(kind: &'static str, id: &str) -> Result<(), PlanError> {
    if !contract::identifier(id) {
        return Err(PlanError::InvalidIdentifier {
            kind,
            id: id.to_owned(),
        });
    }
    if id.len() > contract::MAX_IDENTIFIER_LEN {
        return Err(PlanError::IdentifierTooLong {
            kind,
            id: id.to_owned(),
        });
    }
    if catalog::is_reserved_id(id) {
        return Err(PlanError::ReservedId {
            kind,
            id: id.to_owned(),
        });
    }
    Ok(())
}

fn validate_provider(owner: &str, provider: &str) -> Result<(), PlanError> {
    if !contract::bounded_identifier(provider)
        || provider.bytes().any(|byte| byte.is_ascii_uppercase())
    {
        return Err(PlanError::InvalidProvider {
            owner: owner.to_owned(),
            provider: provider.to_owned(),
        });
    }
    Ok(())
}

fn validate_required_text(owner: &str, field: &'static str, value: &str) -> Result<(), PlanError> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(PlanError::InvalidText {
            owner: owner.to_owned(),
            field,
        });
    }
    Ok(())
}

fn validate_optional_text(
    owner: &str,
    field: &'static str,
    value: Option<&str>,
) -> Result<(), PlanError> {
    if let Some(text) = value {
        validate_required_text(owner, field, text)?;
    }
    Ok(())
}
