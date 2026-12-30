//! The room's authority view: who settles each class, grouped by one axis.

use cw_base::Error;
use formation_store::RosterSeat;
use formation_store::contract::{GrantEffect, GrantOrigin, GrantRecord};
use std::collections::BTreeSet;

use super::catalog::ClassSpec;
use super::guard::GrantRoster;
use super::rule::{self, ALL_WORKSPACES, EffectiveEntry, EffectiveSeat};
use crate::app::roster::catalog::GroupVersion;

/// The axis an authority view groups its lines by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    /// One group per authority class.
    Class,
    /// One group per workspace scope as the grant was entered.
    Workspace,
    /// One group per seat.
    Seat,
    /// One group per rank.
    Rank,
    /// One group per layer an entry came from.
    Origin,
}

impl GroupBy {
    /// Stable wire token for this axis.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::Workspace => "workspace",
            Self::Seat => "seat",
            Self::Rank => "rank",
            Self::Origin => "origin",
        }
    }
}

/// What `grant list` was asked to show; an absent axis and filters mean the active-grant list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListQuery {
    /// Only this seat in the applied roster.
    pub seat: Option<String>,
    /// Group the authority view by this axis; `class` when a filter alone asks for the view.
    pub by: Option<GroupBy>,
    /// Only this authority class.
    pub class: Option<String>,
    /// Only the winners `grant check` selects for this workspace.
    pub workspace: Option<String>,
    /// Only seats of this rank.
    pub rank: Option<String>,
    /// Only lines from this layer.
    pub origin: Option<GrantOrigin>,
    /// In the plain grant list, only entries a seat recorded in the operator's name.
    pub relayed: bool,
    /// Show the stored record including revoked and replaced entries.
    pub history: bool,
}

impl ListQuery {
    /// Whether the query asks for the authority view rather than a seat list or the grant list.
    pub fn is_authority_view(&self) -> bool {
        self.by.is_some()
            || self.class.is_some()
            || self.workspace.is_some()
            || self.rank.is_some()
            || self.origin.is_some()
    }
}

/// One line of the authority view: what one seat settles or is withheld, and under which entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorityLine {
    /// Seat that settles or is withheld the class.
    pub seat: String,
    /// The seat's rank.
    pub rank: String,
    /// The seat's workspace in the applied roster, if any.
    pub seat_workspace: Option<String>,
    /// The winning entry; its `scope` is the grant's own workspace.
    pub entry: EffectiveEntry,
}

impl AuthorityLine {
    fn key(&self, by: GroupBy) -> String {
        match by {
            GroupBy::Class => self.entry.class.clone(),
            GroupBy::Workspace => self.entry.scope.clone(),
            GroupBy::Seat => self.seat.clone(),
            GroupBy::Rank => self.rank.clone(),
            GroupBy::Origin => self.entry.origin.as_str().to_owned(),
        }
    }
}

/// The lines sharing one value of the grouping axis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorityGroup {
    /// The class, workspace scope, seat, rank or origin token the lines share.
    pub key: String,
    /// Who holds a class by default, set only when grouping by class and the class is known.
    pub default_holder: Option<&'static str>,
    /// Lines in roster order, then class order.
    pub lines: Vec<AuthorityLine>,
}

/// The authority view for a room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorityList {
    /// Axis the groups follow.
    pub by: GroupBy,
    /// The filters that produced it.
    pub query: ListQuery,
    /// Groups in axis order.
    pub groups: Vec<AuthorityGroup>,
}

/// Build the authority view over the applied roster under `version`.
pub(super) fn authority_list_for(
    version: GroupVersion,
    roster: &GrantRoster<'_>,
    grants: &[GrantRecord],
    classes: &[ClassSpec<'_>],
    query: ListQuery,
) -> Result<AuthorityList, Error> {
    if let Some(class) = query.class.as_deref() {
        rule::validate_class_for_check(class, classes, grants)?;
    }
    if let Some(workspace) = query.workspace.as_deref() {
        rule::validate_workspace(workspace)?;
    }
    if let Some(rank) = query.rank.as_deref()
        && !version.is_seated_rank(rank)
    {
        let hint = match version {
            GroupVersion::Legacy => "try chief, captain or sergeant",
            GroupVersion::Platoon => "try colonel, major, captain, lieutenant or sergeant",
        };
        return Err(rule::refused(
            "unknown_rank",
            format!("`{rank}` is not a known rank; {hint}"),
        ));
    }
    if let Some(seat) = query.seat.as_deref() {
        super::find_roster_seat(roster.seats, seat)?;
    }
    let by = query.by.unwrap_or(GroupBy::Class);

    let mut order: Vec<String> = classes.iter().map(|spec| spec.name.to_owned()).collect();
    let extra: BTreeSet<&str> = grants
        .iter()
        .filter(|grant| grant.revoked_at.is_none())
        .map(|grant| grant.class.as_str())
        .filter(|class| !order.iter().any(|name| name == class))
        .collect();
    order.extend(extra.into_iter().map(str::to_owned));

    let mut groups: Vec<AuthorityGroup> = Vec::new();
    if by == GroupBy::Class {
        let narrowed = query.seat.is_some()
            || query.rank.is_some()
            || query.workspace.is_some()
            || query.origin.is_some();
        for name in &order {
            if query.class.as_deref().is_some_and(|class| class != name) || narrowed {
                continue;
            }
            groups.push(AuthorityGroup {
                key: name.clone(),
                default_holder: classes
                    .iter()
                    .find(|spec| spec.name == name)
                    .map(|spec| spec.default_holder.label_for(version)),
                lines: Vec::new(),
            });
        }
    }

    for seat in roster.current_seats() {
        if query.seat.as_deref().is_some_and(|name| name != seat.name)
            || query.rank.as_deref().is_some_and(|rank| rank != seat.role)
        {
            continue;
        }
        let effective = rule::effective_for_seat_for(version, seat, roster.seats, grants, classes);
        let mut entries = resolve_in_workspace(
            version,
            &query,
            seat,
            roster.seats,
            grants,
            classes,
            &order,
            effective,
        );
        entries.sort_by_key(|entry| {
            order
                .iter()
                .position(|name| name == &entry.class)
                .unwrap_or(usize::MAX)
        });
        for entry in entries {
            if !matches(&query, &entry) {
                continue;
            }
            let line = AuthorityLine {
                seat: seat.name.clone(),
                rank: seat.role.clone(),
                seat_workspace: seat.workspace.clone(),
                entry,
            };
            let key = line.key(by);
            if let Some(group) = groups.iter_mut().find(|group| group.key == key) {
                group.lines.push(line);
            } else {
                let default_holder = (by == GroupBy::Class)
                    .then(|| {
                        classes
                            .iter()
                            .find(|spec| spec.name == key)
                            .map(|spec| spec.default_holder.label_for(version))
                    })
                    .flatten();
                groups.push(AuthorityGroup {
                    key,
                    default_holder,
                    lines: vec![line],
                });
            }
        }
    }

    match by {
        GroupBy::Class => groups.sort_by_key(|group| {
            order
                .iter()
                .position(|name| *name == group.key)
                .unwrap_or(usize::MAX)
        }),
        GroupBy::Workspace => {
            groups.sort_by_key(|group| (group.key != ALL_WORKSPACES, group.key.clone()));
        }
        GroupBy::Rank | GroupBy::Origin => groups.sort_by_key(|group| group.key.clone()),
        GroupBy::Seat => {}
    }
    Ok(AuthorityList { by, query, groups })
}

/// Narrow one seat's entries to the winners for the filtered workspace.
///
/// A seat's `all` row and its workspace-specific row are separate evaluations. Where the
/// workspace has its own row it is the one `grant check` selects, so the `all` row for that class
/// is dropped before any other filter can leave the overridden row standing. Only a seat whose
/// reach is the whole room (a room's only chief or an unstaffed seat) holds genuine room-wide
/// `all` rows; a chief in a room with several chiefs lists one row per workspace in its reach;
/// a staffed seat assigned a literal workspace — even `"all"` — is confined to that workspace
/// for defaults and rank grants, so for another filtered workspace its classes are evaluated the
/// way `grant check` does and its literal `all` rows are not retained as room-wide authority.
/// Filtering by `all` evaluates the same way: a staffed seat's seat-targeted `all` grants and
/// withholds match there, as `grant check --workspace all` reports, while its defaults and rank
/// grants stay confined to its own workspace. Without a workspace filter every row stays.
#[allow(clippy::too_many_arguments)]
fn resolve_in_workspace(
    version: GroupVersion,
    query: &ListQuery,
    seat: &RosterSeat,
    roster: &[RosterSeat],
    grants: &[GrantRecord],
    classes: &[ClassSpec<'_>],
    order: &[String],
    effective: EffectiveSeat,
) -> Vec<EffectiveEntry> {
    let Some(workspace) = query.workspace.as_deref() else {
        return effective
            .settles
            .into_iter()
            .chain(effective.withheld)
            .collect();
    };
    let room_wide = rule::reach_for(version, seat, roster) == rule::Reach::Room;
    let (mut settles, mut withheld) = (effective.settles, effective.withheld);
    let covered = |entry: &EffectiveEntry| {
        entry.workspace == workspace || (room_wide && entry.workspace == ALL_WORKSPACES)
    };
    let mut present: BTreeSet<String> = settles
        .iter()
        .chain(&withheld)
        .filter(|entry| covered(entry))
        .map(|entry| entry.class.clone())
        .collect();
    for class in order {
        if present.contains(class) {
            continue;
        }
        if let Some(entry) =
            rule::evaluate_one_for(version, seat, class, workspace, roster, grants, classes)
        {
            present.insert(class.clone());
            match entry.effect {
                GrantEffect::Grant => settles.push(entry),
                GrantEffect::Withhold => withheld.push(entry),
            }
        }
    }
    let position = |entry: &EffectiveEntry| {
        order
            .iter()
            .position(|name| *name == entry.class)
            .unwrap_or(usize::MAX)
    };
    settles.sort_by_key(position);
    withheld.sort_by_key(position);
    let specific: BTreeSet<String> = settles
        .iter()
        .chain(&withheld)
        .filter(|entry| entry.workspace == workspace)
        .map(|entry| entry.class.clone())
        .collect();
    settles
        .into_iter()
        .chain(withheld)
        .filter(|entry| {
            entry.workspace == workspace
                || (room_wide
                    && entry.workspace == ALL_WORKSPACES
                    && !specific.contains(&entry.class))
        })
        .collect()
}

fn matches(query: &ListQuery, entry: &EffectiveEntry) -> bool {
    query
        .class
        .as_deref()
        .is_none_or(|class| class == entry.class)
        && query.origin.is_none_or(|origin| origin == entry.origin)
}
