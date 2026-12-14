//! Versioned wire types for proposed shift rosters.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The decoder preserves JSON diagnostics, including line and column.
pub use serde_json::Error as DecodeError;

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
