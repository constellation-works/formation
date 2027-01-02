//! Seat start views, occupancy checks, validated plans and pinned duty values.
//!
//! Shared below `unit` and `group` so roster and unit operations never depend on group staffing.

use cw_base::Error;
use formation_store::GroupTx;
use formation_store::contract::roster::{PlatoonPlan, Rank, UnitKind};
use formation_store::contract::{GroupId, GroupSeatState, SeatStart, SeatStartState};
use serde::Serialize;

use super::plan::{self, ExpandedPlan};
use crate::app::duty;
use crate::runtime::holds_session;

/// The `duty.toml` snapshot a group pinned when it opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DutyPin {
    /// `sha256:` digest of the pinned text.
    pub digest: String,
    /// Path the text was read from.
    pub source: String,
    /// When the text was pinned.
    pub pinned_at: Option<String>,
}

/// A validated plan with its canonical text and digest.
pub(in crate::app) struct Checked {
    pub(in crate::app) expanded: ExpandedPlan,
    canonical: String,
    digest: String,
}

impl Checked {
    pub(in crate::app) fn from_plan(plan: &PlatoonPlan) -> Result<Self, plan::PlanError> {
        let expanded = plan::validate_plan(plan)?;
        // Serializing the decoded plan ignores layout, so a replay with other whitespace matches.
        let canonical = serde_json::to_string(plan).unwrap_or_default();
        let digest = duty::digest(canonical.as_bytes());
        Ok(Self {
            expanded,
            canonical,
            digest,
        })
    }

    pub(in crate::app) fn read(bytes: &[u8]) -> Result<Self, Error> {
        let plan = plan::decode_plan(bytes).map_err(super::plan_error)?;
        Self::from_plan(&plan).map_err(super::plan_error)
    }

    pub(in crate::app) fn replace_plan(
        &self,
        group: &GroupTx<'_>,
        revision: u64,
    ) -> Result<(), Error> {
        group.replace_plan(&self.digest, &self.canonical, revision)
    }

    pub(in crate::app) fn canonical(&self) -> &str {
        &self.canonical
    }

    pub(in crate::app) fn digest(&self) -> &str {
        &self.digest
    }

    pub(in crate::app) fn colonel(&self) -> &str {
        self.expanded
            .seats
            .iter()
            .find(|seat| seat.rank == Rank::Colonel)
            .map_or("", |seat| seat.name.as_str())
    }

    pub(in crate::app) fn battalion(&self) -> &str {
        self.expanded
            .units
            .iter()
            .find(|unit| unit.kind == UnitKind::Battalion)
            .map_or("", |unit| unit.id.as_str())
    }
}

/// Whether the session verified for `start` still holds the seat at the bound generation.
///
/// The start's state is left to the caller: a failed replacement keeps that session bound.
pub(in crate::app) fn start_holds_seat(start: &SeatStart, state: Option<&GroupSeatState>) -> bool {
    state.is_some_and(|state| {
        holds_session(state)
            && state.session_id == start.session_id
            && start.generation == Some(state.generation)
    })
}

/// The start label a seat shows and the action it still owes, which is none once it has joined
/// or retired.
pub(in crate::app) fn start_view(
    start: Option<&SeatStart>,
    state: Option<&GroupSeatState>,
    fresh_action: impl FnOnce() -> String,
) -> (&'static str, Option<String>) {
    if state.is_some_and(|state| state.retired_at.is_some()) {
        return ("retired", None);
    }
    let joined = state.is_some_and(holds_session);
    let online = start.is_some_and(|start| {
        start.state == SeatStartState::Online && start_holds_seat(start, state)
    });
    let label = if online {
        "online"
    } else if joined {
        "joined"
    } else {
        start.map_or("planned", |start| start.state.as_str())
    };
    let action = (!joined).then(|| start.map_or_else(fresh_action, |start| start.action.clone()));
    (label, action)
}

/// English indefinite article (`a` or `an`) for a provider or noun phrase.
pub(in crate::app) fn indefinite_article(word: &str) -> &'static str {
    if word
        .as_bytes()
        .first()
        .is_some_and(|byte| matches!(byte.to_ascii_lowercase(), b'a' | b'e' | b'i' | b'o' | b'u'))
    {
        "an"
    } else {
        "a"
    }
}

/// How a seat that has no session yet is told to join.
pub(in crate::app) fn start_action(
    group: &GroupId,
    seat: &str,
    rank: Rank,
    provider: Option<&str>,
) -> String {
    let opener = if rank == Rank::Colonel {
        "from the opening chat".to_owned()
    } else {
        let host = provider.map_or_else(
            || "an agent".to_owned(),
            |provider| format!("{} {provider}", indefinite_article(provider)),
        );
        format!("in {host} session")
    };
    format!("join {opener}: {}", join_command(group, seat))
}

/// A copyable join command for validated group and seat identifiers.
pub(in crate::app) fn join_command(group: &GroupId, seat: &str) -> String {
    if group.as_ref().starts_with('-') || seat.starts_with('-') {
        format!("formation mail join --group={group} -- {seat}")
    } else {
        format!("formation mail join {seat} --group {group}")
    }
}
