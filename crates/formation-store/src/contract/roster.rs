//! Versioned wire types for proposed shift rosters.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The decoder preserves JSON diagnostics, including line and column.
pub use serde_json::Error as DecodeError;

/// Reserved identity of the human operator commanding an army group in platoon command.
pub const GENERAL: &str = "general";

/// Removed legacy rank name that platoon command does not admit.
pub const AIDE: &str = "aide";

/// Current wire version of a platoon plan document.
pub const PLATOON_PLAN_VERSION: u32 = 1;

/// A draft roster describes seats and directed routes. It grants no authority.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roster {
    /// Wire format version.
    pub version: u32,
    /// Named seats in the shift.
    pub seats: Vec<Seat>,
    /// Proposed one-way communication routes.
    pub routes: Vec<Route>,
    /// Absolute path to the Formation skill directory.
    pub skill: Option<String>,
    /// Absolute path to the house rules.
    pub house_rules: Option<String>,
    /// Repository context keyed by the roster's workspace names.
    #[serde(default)]
    pub workspaces: BTreeMap<String, Workspace>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
/// Optional repository context for a workspace.
pub struct Workspace {
    /// Host-qualified workspace selector.
    pub selector: Option<String>,
    /// Repository name.
    pub repo: Option<String>,
    /// Integration branch.
    pub base: Option<String>,
}

/// A role and the host interface used by its operator.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seat {
    /// Unique, case-sensitive seat name.
    pub name: String,
    /// Formation duty.
    pub role: Role,
    /// Where the session is expected to run.
    pub host: Host,
    /// Workspace whose work this seat covers.
    pub workspace: Option<String>,
    /// Additional assigned workspaces in roster order.
    #[serde(default)]
    pub workspaces: Option<Vec<String>>,
    /// Expected model.
    pub model: Option<String>,
    /// Expected effort.
    pub effort: Option<String>,
    /// Assignment record.
    pub record: Option<String>,
    /// Parent seat, or None for the admiral.
    pub reports_to: Option<String>,
    /// Expected task crew.
    pub crew: Option<String>,
}

impl Seat {
    /// Ordered, deduplicated assigned workspaces, with `workspace` first when both occur.
    pub fn assigned_workspaces(&self) -> Vec<String> {
        merge_workspaces(self.workspace.as_deref(), self.workspaces.as_deref())
    }
}

/// Duties that a seat can hold.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    /// Coordinates the shift.
    Chief,
    /// Relays the operator’s directions.
    Aide,
    /// Owns one workspace.
    Captain,
    /// Leads an assigned unit of work.
    Lieutenant,
    /// Triages reports for a captain.
    Sergeant,
    /// Observes the workspace and reports changes.
    Sentry,
    /// Advises on a subject across units.
    Specialist,
    /// Advises the chief or admiral.
    Advisor,
    /// Executes assigned work.
    Worker,
}

impl Role {
    /// Parse a stable role wire name.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "chief" => Some(Self::Chief),
            "aide" => Some(Self::Aide),
            "captain" => Some(Self::Captain),
            "lieutenant" => Some(Self::Lieutenant),
            "sergeant" => Some(Self::Sergeant),
            "sentry" => Some(Self::Sentry),
            "specialist" => Some(Self::Specialist),
            "advisor" => Some(Self::Advisor),
            "worker" => Some(Self::Worker),
            _ => None,
        }
    }

    /// Stable wire name of this role.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Chief => "chief",
            Self::Aide => "aide",
            Self::Captain => "captain",
            Self::Lieutenant => "lieutenant",
            Self::Sergeant => "sergeant",
            Self::Sentry => "sentry",
            Self::Specialist => "specialist",
            Self::Advisor => "advisor",
            Self::Worker => "worker",
        }
    }
}

/// Expected user interface or worker process.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Host {
    /// A session in Claude Desktop.
    ClaudeDesktop,
    /// A session in Codex Desktop.
    CodexDesktop,
    /// A session in Antigravity.
    Antigravity,
    /// A session controlled by a background host.
    Headless,
}

/// One directed pair of seat names.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// Sending seat.
    pub from: String,
    /// Receiving seat.
    pub to: String,
}

/// Platoon-command rank wire names. There is no aide.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum Rank {
    /// Human operator commanding the army group.
    General,
    /// Runs the group's sole battalion and administers the group.
    Colonel,
    /// Advises the colonel on a subject without operational command.
    Major,
    /// Optional company commander coordinating one to five platoons.
    Captain,
    /// Commands one repository platoon on one provider family.
    Lieutenant,
    /// Commands one squad and directs up to two concurrent private subagents.
    Sergeant,
    /// Temporary subagent helper working under a sergeant without a Formation seat.
    Private,
}

impl Rank {
    /// Every platoon-command rank in hierarchy order.
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Colonel,
        Self::Major,
        Self::Captain,
        Self::Lieutenant,
        Self::Sergeant,
        Self::Private,
    ];

    /// Parse a full platoon-command rank wire name.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "general" => Some(Self::General),
            "colonel" => Some(Self::Colonel),
            "major" => Some(Self::Major),
            "captain" => Some(Self::Captain),
            "lieutenant" => Some(Self::Lieutenant),
            "sergeant" => Some(Self::Sergeant),
            "private" => Some(Self::Private),
            _ => None,
        }
    }

    /// Stable wire name of this rank.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Colonel => "colonel",
            Self::Major => "major",
            Self::Captain => "captain",
            Self::Lieutenant => "lieutenant",
            Self::Sergeant => "sergeant",
            Self::Private => "private",
        }
    }
}

/// Platoon-command unit kinds from echelon 5 down to echelon 1.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum UnitKind {
    /// Echelon 5: human-commanded session root.
    ArmyGroup,
    /// Echelon 4: one colonel-commanded battalion per group.
    Battalion,
    /// Echelon 3: optional captain-commanded group of one to five platoons.
    Company,
    /// Echelon 2: one repository, one provider family, zero or more squads.
    Platoon,
    /// Echelon 1: one feature or worktree, up to three members including the sergeant.
    Squad,
}

impl UnitKind {
    /// Every unit kind from highest echelon to lowest.
    pub const ALL: [Self; 5] = [
        Self::ArmyGroup,
        Self::Battalion,
        Self::Company,
        Self::Platoon,
        Self::Squad,
    ];

    /// Parse a reserved unit kind wire name.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "army-group" => Some(Self::ArmyGroup),
            "battalion" => Some(Self::Battalion),
            "company" => Some(Self::Company),
            "platoon" => Some(Self::Platoon),
            "squad" => Some(Self::Squad),
            _ => None,
        }
    }

    /// Stable wire name of this unit kind.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::ArmyGroup => "army-group",
            Self::Battalion => "battalion",
            Self::Company => "company",
            Self::Platoon => "platoon",
            Self::Squad => "squad",
        }
    }
}

/// Primary execution mode for a platoon.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PlatoonMode {
    /// Squads implement claimed work; opens with a lieutenant and initial squad.
    Attack,
    /// Automation processes the backlog; opens with a lieutenant alone.
    Defend,
}

impl PlatoonMode {
    /// Every supported platoon mode.
    pub const ALL: [Self; 2] = [Self::Attack, Self::Defend];

    /// Parse a platoon mode wire name.
    #[must_use]
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "attack" => Some(Self::Attack),
            "defend" => Some(Self::Defend),
            _ => None,
        }
    }

    /// Stable wire name of this mode.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Attack => "attack",
            Self::Defend => "defend",
        }
    }
}

/// A draft platoon-command plan describing units, advisors and temporary helpers.
///
/// Offline validation checks structure and constraints only; it grants no routes or authority.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlatoonPlan {
    /// Plan wire format version.
    pub version: u32,
    /// Optional group identifier for the army group.
    #[serde(default)]
    pub group: Option<String>,
    /// Planned units in the hierarchy tree.
    #[serde(default)]
    pub units: Vec<PlanUnit>,
    /// Advisory majors reporting directly to the colonel.
    #[serde(default)]
    pub advisors: Vec<PlanAdvisor>,
}

/// One planned unit node in a [`PlatoonPlan`].
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanUnit {
    /// Unique non-reserved unit identifier.
    pub id: String,
    /// Unit kind in the echelon hierarchy.
    pub kind: UnitKind,
    /// Parent unit identifier in the tree, if not at the root.
    #[serde(default)]
    pub parent: Option<String>,
    /// Repository owned by a platoon.
    #[serde(default)]
    pub repo: Option<String>,
    /// Provider family (required on platoons; must match parent platoon on squads).
    #[serde(default)]
    pub provider: Option<String>,
    /// Execution mode for a platoon.
    #[serde(default)]
    pub mode: Option<PlatoonMode>,
    /// Optional explicit commander seat name override.
    #[serde(default)]
    pub seat: Option<String>,
    /// Optional external model policy name (never ranked by core).
    #[serde(default)]
    pub model: Option<String>,
    /// Optional external effort policy string.
    #[serde(default)]
    pub effort: Option<String>,
    /// Temporary private subagents working under a squad's sergeant.
    #[serde(default)]
    pub privates: Vec<PlanPrivate>,
}

/// An advisory seat attached to the battalion.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanAdvisor {
    /// Unique non-reserved advisor identifier.
    pub id: String,
    /// Advisor rank (must be `major`).
    #[serde(default = "default_major")]
    pub rank: Rank,
    /// Advisory subject, such as `architecture` or `research`.
    pub subject: String,
    /// Optional parent unit identifier (defaults to the battalion).
    #[serde(default)]
    pub parent: Option<String>,
    /// Optional explicit seat name override.
    #[serde(default)]
    pub seat: Option<String>,
    /// Optional provider family.
    #[serde(default)]
    pub provider: Option<String>,
    /// Optional external model policy name.
    #[serde(default)]
    pub model: Option<String>,
    /// Optional external effort policy string.
    #[serde(default)]
    pub effort: Option<String>,
}

/// One temporary private subagent counted toward a squad's member limit without a seat.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanPrivate {
    /// Unique non-reserved helper identifier.
    pub id: String,
    /// Optional provider family; inherits the platoon's provider when omitted.
    #[serde(default)]
    pub provider: Option<String>,
    /// Optional external model policy name.
    #[serde(default)]
    pub model: Option<String>,
    /// Optional external effort policy string.
    #[serde(default)]
    pub effort: Option<String>,
}

/// Decode the roster. Semantic checks belong to the core crate.
///
/// # Errors
/// Returns the JSON decoder's diagnostic for malformed input or unknown fields.
pub fn decode(bytes: &[u8]) -> Result<Roster, DecodeError> {
    use serde::de::Error as _;
    use serde_json::Value;

    // Inspect key presence before decoding the new values. Older readers refused the
    // keys themselves, so a null or incorrectly typed value must also be refused.
    let document: Value = serde_json::from_slice(bytes)?;
    if matches!(document["version"].as_u64(), Some(1 | 2)) {
        for field in ["skill", "house_rules", "workspaces"] {
            if document.get(field).is_some() {
                return Err(DecodeError::custom(format!("unknown field `{field}`")));
            }
        }
        if document["seats"]
            .as_array()
            .is_some_and(|seats| seats.iter().any(|seat| seat.get("crew").is_some()))
        {
            return Err(DecodeError::custom("unknown field `crew`"));
        }
    }
    serde_json::from_slice(bytes)
}

/// Decode a platoon plan document. Semantic validation belongs to the core crate.
///
/// # Errors
/// Returns the JSON decoder's diagnostic for malformed input or unknown fields.
pub fn decode_plan(bytes: &[u8]) -> Result<PlatoonPlan, DecodeError> {
    serde_json::from_slice(bytes)
}

fn default_major() -> Rank {
    Rank::Major
}

/// Borrowed, primary-first traversal of the workspaces a seat names: `primary`, then `extra` in
/// list order. The iterator yields a name again when the list repeats it or the primary; callers
/// that need each name once deduplicate (see [`merge_workspaces`]) or collect into a set.
pub(crate) fn workspace_names<'a>(
    primary: Option<&'a str>,
    extra: Option<&'a [String]>,
) -> impl Iterator<Item = &'a str> {
    primary
        .into_iter()
        .chain(extra.unwrap_or_default().iter().map(String::as_str))
}

/// Ordered, deduplicated union of `workspace` and `workspaces`, with `workspace` first.
///
/// Deduplication keeps the first occurrence of each name.
pub fn merge_workspaces(primary: Option<&str>, extra: Option<&[String]>) -> Vec<String> {
    let mut assigned: Vec<String> = Vec::new();
    for workspace in workspace_names(primary, extra) {
        if !assigned.iter().any(|existing| existing == workspace) {
            assigned.push(workspace.to_owned());
        }
    }
    assigned
}
