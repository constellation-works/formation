//! House catalog subject and rule record shapes.

use serde::Serialize;

/// How long a rule remains in effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleLifetime {
    /// Ends with the room.
    Day,
    /// Loaded from the operator's house catalog.
    Standing,
}

impl RuleLifetime {
    /// Parse a stored wire token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "day" => Some(Self::Day),
            "standing" => Some(Self::Standing),
            _ => None,
        }
    }

    /// Stable wire token for this lifetime.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Standing => "standing",
        }
    }
}

/// Where a rule originated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleOrigin {
    /// Standing rule loaded from the house catalog.
    House,
    /// Day rule entered in the room.
    Day,
}

impl RuleOrigin {
    /// Parse a stored wire token.
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "house" => Some(Self::House),
            "day" => Some(Self::Day),
            _ => None,
        }
    }

    /// Stable wire token for this origin.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::House => "house",
            Self::Day => "day",
        }
    }
}

/// One subject declared in a version 2 house catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HouseSubject {
    /// Stable subject identifier.
    pub name: String,
    /// Short description of what the subject covers.
    pub covers: String,
}

/// One stored rule record (active or retired).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleRecord {
    /// Monotonic row sequence within the room.
    pub seq: i64,
    /// Short rule slug, unique among active rules in the room.
    pub id: String,
    /// One-sentence imperative rule text.
    pub rule: String,
    /// Ranks, seat names, or `["all"]`.
    pub to: Vec<String>,
    /// Workspace names, or `["all"]`.
    pub workspaces: Vec<String>,
    /// One to three declared subject names.
    pub about: Vec<String>,
    /// Operator direction source text.
    pub source: String,
    /// Ids of rules this rule replaces.
    pub supersedes: Vec<String>,
    /// Ids of wider rules this rule replaces in its own scope only.
    pub instead_of: Vec<String>,
    /// Ids of same-subject rules that stay in force alongside this one.
    pub beside: Vec<String>,
    /// Optional gate description that enforces this rule.
    pub enforced_by: Option<String>,
    /// Lifetime (`day` or `standing`).
    pub lifetime: RuleLifetime,
    /// Origin (`house` or `day`).
    pub origin: RuleOrigin,
    /// Seat that entered the record, or `None` outside a session.
    pub entered_by: Option<String>,
    /// Unix seconds when the record was entered.
    pub entered_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when entered.
    pub entered_at_ns: i64,
    /// Unix seconds when retired, if retired.
    pub retired_at: Option<i64>,
    /// Seat that retired the record, if retired.
    pub retired_by: Option<String>,
}

/// Parameters for inserting a new rule record.
pub struct NewRule<'a> {
    /// Short rule slug.
    pub id: &'a str,
    /// One-sentence imperative rule text.
    pub rule: &'a str,
    /// Ranks, seat names, or `["all"]`.
    pub to: &'a [String],
    /// Workspace names, or `["all"]`.
    pub workspaces: &'a [String],
    /// One to three declared subject names.
    pub about: &'a [String],
    /// Operator direction source text.
    pub source: &'a str,
    /// Ids of rules this rule replaces.
    pub supersedes: &'a [String],
    /// Ids of wider rules this rule replaces in its own scope only.
    pub instead_of: &'a [String],
    /// Ids of same-subject rules that stay in force alongside this one.
    pub beside: &'a [String],
    /// Optional gate description that enforces this rule.
    pub enforced_by: Option<&'a str>,
    /// Lifetime (`day` or `standing`).
    pub lifetime: RuleLifetime,
    /// Origin (`house` or `day`).
    pub origin: RuleOrigin,
    /// Seat that entered the record, or `None` outside a session.
    pub entered_by: Option<&'a str>,
    /// Unix seconds when entered.
    pub entered_at: i64,
    /// Sub-second nanoseconds (`0..1_000_000_000`) when entered.
    pub entered_at_ns: i64,
}
