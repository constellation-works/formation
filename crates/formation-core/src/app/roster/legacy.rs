//! Seats and briefs of a legacy room, for `roster list` and `roster show`.
//!
//! Reads one snapshot and writes nothing. Ranks keep the names the room stored.

use cw_base::{Error, Kind};
use formation_store::contract::{ADMIRAL, GroupId};
use formation_store::{RosterSeat, Snapshot};
use std::collections::BTreeMap;

use super::brief::{self, Source};
use super::lifecycle::GroupStatus;
use super::seat::{
    BriefSource, SeatBrief, SeatBriefLine, SeatDetail, SeatListEntry, SeatListFilter, SeatListing,
    render_brief_text,
};
use crate::composition::{self, ReadTarget};
use crate::runtime::presence::{SeatStatus, mailbox_statuses};

/// The rank shown for a seat that joined the room but was never on a roster.
const UNLISTED: &str = "unlisted";

/// One seat's stored assignment, if it had one, and its mailbox, if it joined.
pub(in crate::app) struct Seat {
    name: String,
    pub(in crate::app) roster: Option<RosterSeat>,
    live: Option<SeatStatus>,
}

impl Seat {
    fn rank(&self) -> &str {
        self.roster
            .as_ref()
            .map_or(UNLISTED, |entry| entry.role.as_str())
    }

    fn workspaces(&self) -> Vec<String> {
        self.roster
            .as_ref()
            .map(RosterSeat::assigned_workspaces)
            .unwrap_or_default()
    }
}

/// Joined seats absent from the roster have no filed or live brief.
pub(in crate::app) struct BriefInputs {
    pub roster: Vec<RosterSeat>,
    pub authority: Result<super::Authority, Error>,
}

/// A legacy room selected by name.
pub(in crate::app) struct Room {
    name: String,
    pub(in crate::app) snapshot: Snapshot,
    status: GroupStatus,
}

impl Room {
    pub(super) fn list(&self, filter: SeatListFilter, now: i64) -> Result<SeatListing, Error> {
        let seats =
            self.seats(now)?
                .into_iter()
                .filter(|seat| {
                    filter
                        .rank
                        .as_deref()
                        .is_none_or(|rank| seat.rank() == rank)
                })
                // A legacy seat has no unit, so a unit selects by workspace, as in a group.
                .filter(|seat| {
                    filter.unit.as_deref().is_none_or(|unit| {
                        seat.workspaces().iter().any(|workspace| workspace == unit)
                    })
                })
                // Legacy seats were never retired.
                .filter(|_| filter.active != Some(false))
                .map(|seat| self.entry(seat))
                .collect();
        Ok(SeatListing {
            group: Some(self.name.clone()),
            all_groups: false,
            rank_filter: filter.rank,
            unit_filter: filter.unit,
            active_filter: filter.active,
            seats,
            grants_authority: false,
            grants_routes: false,
        })
    }

    pub(in crate::app) fn lookup(&self, name: &str, now: i64) -> Result<Seat, Error> {
        self.seats(now)?
            .into_iter()
            .find(|seat| seat.name == name)
            .ok_or_else(|| self.unknown_seat(name))
    }

    pub(in crate::app) fn show(
        &self,
        seat: Seat,
        brief: Option<BriefInputs>,
    ) -> Result<SeatDetail, Error> {
        let name = &seat.name;
        let mut detail = SeatBrief {
            filed_at: None,
            filed_by: None,
            filed_bytes: 0,
            filed_limit_bytes: brief::rule::MAX_CARD_BYTES,
            lines: Vec::new(),
            text: String::new(),
        };
        let mut crew = None;
        if let Some(BriefInputs { roster, authority }) = brief {
            let card = brief::compose(&self.snapshot, &self.name, name, &roster, authority)?;
            detail.filed_at = card.filed_at;
            detail.filed_by = card.filed_by;
            for line in card.lines {
                let source = match line.source {
                    Source::Room => BriefSource::Group,
                    Source::Filed => {
                        detail.filed_bytes += line.text.len();
                        BriefSource::Filed
                    }
                };
                if line.label == "crew" {
                    crew = Some(line.text.clone());
                }
                detail.lines.push(SeatBriefLine {
                    label: line.label,
                    source,
                    text: line.text,
                });
            }
        }
        detail.text = render_brief_text(name, seat.rank(), &self.name, &detail.lines);
        let entry = self.entry(seat);
        Ok(SeatDetail {
            group: entry.group,
            group_status: entry.group_status,
            seat: entry.seat,
            rank: entry.rank,
            unit: None,
            workspace: entry.workspace,
            workspaces: entry.workspaces,
            reports_to: entry.reports_to,
            provider: None,
            model: entry.model,
            effort: entry.effort,
            record: entry.record,
            crew,
            active: true,
            state: entry.state,
            generation: None,
            session_bound: false,
            held: entry.held,
            seen: entry.seen,
            retired_at: None,
            title: entry.title,
            duty: None,
            brief: detail,
            history: Vec::new(),
            grants_authority: false,
            grants_routes: false,
        })
    }

    /// Every seat on the roster or joined to the room, in name order.
    fn seats(&self, now: i64) -> Result<Vec<Seat>, Error> {
        let mut seats: BTreeMap<String, Seat> = BTreeMap::new();
        for seat in self.snapshot.roster().seats()? {
            seats.insert(
                seat.name.clone(),
                Seat {
                    name: seat.name.clone(),
                    roster: Some(seat),
                    live: None,
                },
            );
        }
        for mut live in mailbox_statuses(self.snapshot.seats().mailboxes()?, now) {
            if live.name == ADMIRAL {
                continue;
            }
            if self.status == GroupStatus::Closed {
                live.held = Some(false);
            }
            let name = live.name.clone();
            let seat = seats.entry(name.clone()).or_insert(Seat {
                name,
                roster: None,
                live: None,
            });
            seat.live = Some(live);
        }
        Ok(seats.into_values().collect())
    }

    /// The title is built here, never the one a seat wrote: the list cannot mark a filed line.
    fn entry(&self, seat: Seat) -> SeatListEntry {
        let held = seat.live.as_ref().and_then(|live| live.held);
        let state = match (&seat.live, held) {
            (None, _) => "planned",
            (Some(_), Some(true)) => "online",
            (Some(_), _) => "offline",
        };
        let rank = seat.rank().to_owned();
        let workspaces = seat.workspaces();
        let roster = seat.roster.as_ref();
        let title = format!("[{}] {}", self.name, seat.name);
        SeatListEntry {
            group: self.name.clone(),
            group_status: self.status,
            seat: seat.name,
            rank,
            unit: None,
            workspace: roster.and_then(|entry| entry.workspace.clone()),
            workspaces,
            reports_to: roster
                .map_or("none", |entry| {
                    entry.reports_to.as_deref().unwrap_or(ADMIRAL)
                })
                .to_owned(),
            model: roster.and_then(|entry| entry.model.clone()),
            effort: roster.and_then(|entry| entry.effort.clone()),
            record: roster.and_then(|entry| entry.record.clone()),
            title,
            active: true,
            state,
            generation: None,
            session_bound: false,
            held,
            seen: seat.live.and_then(|live| live.seen),
            retired_at: None,
            grants_authority: false,
            grants_routes: false,
        }
    }

    fn unknown_seat(&self, name: &str) -> Error {
        Error::new(
            Kind::Refused,
            "seat_not_on_roster",
            std::io::Error::other(format!(
                "seat `{name}` is not in group `{group}`; `roster list --group {group}` \
                 lists its seats",
                group = self.name
            )),
        )
    }
}

/// The legacy room the invocation selects, or `None` when it selects a current group.
pub(in crate::app) fn find(env: &crate::Env) -> Result<Option<Room>, Error> {
    let ReadTarget::Named(name) = composition::resolve_read_target(env)? else {
        return Ok(None);
    };
    let Ok(id) = GroupId::try_new(name.clone()) else {
        return Ok(None);
    };
    if let Some(home) = composition::open_existing_home_store(env)?
        && home.read_compat()?.groups().get(&id)?.is_some()
    {
        return Ok(None);
    }
    let Some(store) = composition::legacy_room(env, &name)? else {
        return Ok(None);
    };
    let snapshot = store.read_compat()?;
    let status = if snapshot.closure()?.is_some() {
        GroupStatus::Closed
    } else {
        GroupStatus::Active
    };
    Ok(Some(Room {
        name,
        snapshot,
        status,
    }))
}
