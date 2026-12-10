//! The audit log's record shape.
//!
//! The core's audit boundary records command and hook-delivery outcomes.
//! An event holds stable identifiers and structured input evidence (STD-08 R11).
//! Free-form input values and error text stay out of the record (STD-05 R13).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
use time::OffsetDateTime;

use super::HookProvider;

/// How an audited command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditStatus {
    /// The command completed.
    Success,
    /// The command returned an error, or never reported a result (a panic or
    /// an early return), which reads as failure, never as success (STD-02 R29).
    Failure,
}

/// The evidence retained for a named audit input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditInput {
    /// A supplied value withheld from the audit log.
    Redacted,
    /// An optional input whose value was omitted.
    Absent,
    /// A numeric record identifier.
    Integer(i64),
    /// The id of a request the command named, recorded only after the command matched it to a
    /// stored request.
    Request(String),
    /// A typed command flag.
    Flag(bool),
    /// A wait or interval.
    Duration(Duration),
    /// The host provider for a hook delivery.
    Provider(HookProvider),
    /// Validated field identifiers, without their values.
    Labels(Vec<String>),
}

impl AuditInput {
    /// Record only whether a protected optional input was supplied.
    #[must_use]
    pub fn redacted_if(present: bool) -> Self {
        if present {
            Self::Redacted
        } else {
            Self::Absent
        }
    }
}

/// One audited command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    /// When the command started.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// The OS user name that invoked the command, or `None` when unset.
    #[serde(default)]
    pub actor: Option<String>,
    /// Resolved seat when recorded, or `admiral` for a terminal call with no agent session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// Whether the call came from a terminal, which only an admiral call records.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// The command path, such as `note add`.
    pub command: String,
    /// Evidence keyed by input name. `None` denotes a row written before inputs were recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<BTreeMap<String, AuditInput>>,
    /// How it ended.
    pub status: AuditStatus,
    /// The id of the record it acted on, when it names one.
    #[serde(default)]
    pub target: Option<String>,
    /// The stable error code on failure (STD-01 R19); never the message.
    #[serde(default)]
    pub error_code: Option<String>,
    /// Wall time from start to result, in milliseconds.
    pub duration_ms: u64,
}
