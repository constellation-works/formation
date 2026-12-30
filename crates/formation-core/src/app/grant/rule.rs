//! Pure validation, precedence evaluation and notification formatting for grants.

use cw_base::{Error, Kind};
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ADMIRAL, GENERAL, GrantEffect, GrantLifetime, GrantOrigin, GrantRecord, GrantTargetKind,
    bounded_identifier,
};
use formation_store::{Role, RosterSeat};
use std::collections::BTreeSet;

use super::catalog::{ClassSpec, DefaultHolder, names_list};
use super::guard::GrantRoster;
use crate::app::roster::catalog::GroupVersion;
use crate::app::roster::chain;

/// Wildcard workspace matching every workspace in the room.
pub const ALL_WORKSPACES: &str = "all";

const MAX_TEXT_LEN: usize = 4096;

/// One effective authority line for a seat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveEntry {
    /// Authority class identifier.
    pub class: String,
    /// Workspace the seat settles the class in (`"all"` or a specific workspace name).
    pub workspace: String,
    /// The winning grant's own workspace as entered (`"all"` or a workspace name); a catalog
    /// default has no entry and takes the workspace it applies in.
    pub scope: String,
    /// Layer where the winning entry came from.
    pub origin: GrantOrigin,
    /// Whether the winning entry grants or withholds authority.
    pub effect: GrantEffect,
    /// Winning room grant identifier, or `None` for a catalog default.
    pub grant_id: Option<i64>,
    /// Optional condition in words from the winning grant.
    pub limit: Option<String>,
    /// Whether the winning grant was entered by its own holder.
    pub self_entered: bool,
    /// Seat that recorded the winning entry in the operator's name; none for the operator's own.
    pub relayed_by: Option<String>,
}

impl EffectiveEntry {
    /// Wire token naming where this line came from (`catalog`, `grant` or `withhold`).
    pub fn from_kind(&self) -> &'static str {
        match (self.origin, self.effect) {
            (GrantOrigin::Catalog, _) => "catalog",
            (_, GrantEffect::Grant) => "grant",
            (_, GrantEffect::Withhold) => "withhold",
        }
    }
}

/// Effective authority resolved for one seat in the applied roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveSeat {
    /// Seat name.
    pub seat: String,
    /// Seat role wire name.
    pub role: String,
    /// Seat workspace, if any.
    pub workspace: Option<String>,
    /// Classes and workspaces the seat may settle now.
    pub settles: Vec<EffectiveEntry>,
    /// Classes and workspaces explicitly withheld from the seat.
    pub withheld: Vec<EffectiveEntry>,
}

impl EffectiveSeat {
    fn empty(seat: &RosterSeat) -> Self {
        Self {
            seat: seat.name.clone(),
            role: seat.role.clone(),
            workspace: seat.workspace.clone(),
            settles: Vec::new(),
            withheld: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Refusal(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Precedence {
    target_rank: u8,
    workspace_rank: u8,
    origin_rank: u8,
    entered_at: i64,
    entered_at_ns: i64,
    effect_rank: u8,
    id: i64,
}

/// Where a seat's rank grants and catalog defaults apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Reach<'a> {
    /// Every workspace in the room: a room's only chief, or a seat with no workspace.
    Room,
    /// The workspaces a staffed seat below chief is assigned (`workspace` plus `workspaces`).
    Workspaces(BTreeSet<&'a str>),
    /// The workspaces staffed beneath a chief in a room with more than one chief. Seat grants
    /// to the chief are confined here too, and an empty set reaches nothing.
    Division(BTreeSet<&'a str>),
}

impl Reach<'_> {
    /// Whether a query for `workspace` falls inside this reach.
    fn covers(&self, workspace: &str) -> bool {
        match self {
            Self::Room => true,
            Self::Workspaces(own) => own.contains(workspace),
            Self::Division(staffed) => staffed.contains(workspace),
        }
    }
}

pub(super) fn refused(code: &'static str, message: impl Into<String>) -> Error {
    Error::new(Kind::Refused, code, Refusal(message.into()))
}

pub(super) fn validate_class_for_mutation_for<'a>(
    version: GroupVersion,
    class: &str,
    catalog: &'a [ClassSpec<'a>],
) -> Result<&'a ClassSpec<'a>, Error> {
    let Some(spec) = catalog.iter().find(|entry| entry.name == class) else {
        return Err(refused(
            "unknown_class",
            format!(
                "unknown authority class `{class}`; valid classes: {}",
                names_list(catalog)
            ),
        ));
    };
    if !spec.grantable {
        let operator = version.operator();
        return Err(refused(
            "class_not_grantable",
            format!("class `{class}` stays with the {operator} and can never be granted"),
        ));
    }
    Ok(spec)
}

pub(super) fn validate_class_for_check<'a>(
    class: &str,
    catalog: &'a [ClassSpec<'a>],
    grants: &[GrantRecord],
) -> Result<Option<&'a ClassSpec<'a>>, Error> {
    if let Some(spec) = catalog.iter().find(|entry| entry.name == class) {
        return Ok(Some(spec));
    }
    if grants.iter().any(|grant| grant.class == class) {
        return Ok(None);
    }
    Err(refused(
        "unknown_class",
        format!(
            "unknown authority class `{class}`; valid classes: {}",
            names_list(catalog)
        ),
    ))
}

pub(super) fn validate_workspace(workspace: &str) -> Result<&str, Error> {
    if workspace == ALL_WORKSPACES || bounded_identifier(workspace) {
        Ok(workspace)
    } else {
        Err(refused(
            "invalid_workspace",
            "invalid workspace (use `all` or 1-96 ASCII letters, digits, hyphens or underscores)",
        ))
    }
}

/// Validate a workspace for `grant add` and `grant withhold`.
///
/// Spelling is checked first (`invalid_workspace`), then the name must be `all`
/// (exact case) or a workspace some seat in the applied roster is assigned.
/// Anything else is refused with the same `unknown_workspace` rule and message
/// as `request open`, so a typo or an `ALL` case slip stores nothing.
pub(super) fn validate_write_workspace<'a>(
    workspace: &'a str,
    roster: &'a [RosterSeat],
) -> Result<&'a str, Error> {
    validate_workspace(workspace)?;
    if workspace == ALL_WORKSPACES
        || roster
            .iter()
            .flat_map(RosterSeat::assigned_workspace_names)
            .any(|name| name == workspace)
    {
        return Ok(workspace);
    }
    let names: BTreeSet<&str> = roster
        .iter()
        .flat_map(RosterSeat::assigned_workspace_names)
        .collect();
    let names = names
        .iter()
        .map(|name| format!(", `{name}`"))
        .collect::<String>();
    Err(refused(
        "unknown_workspace",
        format!("workspace {workspace:?} is not in the applied roster; choose `all`{names}"),
    ))
}

pub(super) fn validate_lifetime(lifetime: &str) -> Result<GrantLifetime, Error> {
    match lifetime {
        "day" => Ok(GrantLifetime::Day),
        "standing" => Err(refused(
            "invalid_lifetime",
            "only day grants are supported; use `--for day`",
        )),
        _ => Err(refused(
            "invalid_lifetime",
            format!("invalid lifetime `{lifetime}`; use `--for day`"),
        )),
    }
}

pub(super) fn resolve_source_for(
    version: GroupVersion,
    source: Option<&str>,
    operator: bool,
) -> Result<&str, Error> {
    match source {
        Some(value) => validate_source(value),
        None if operator => Ok(version.operator()),
        None => Err(refused(
            "source_required",
            format!(
                "`--source` must name where the {} gave this direction",
                version.operator()
            ),
        )),
    }
}

pub(super) fn validate_source(source: &str) -> Result<&str, Error> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err(refused(
            "source_required",
            "`--source` must name where the general gave this direction",
        ));
    }
    if trimmed.len() > MAX_TEXT_LEN {
        return Err(refused(
            "invalid_source",
            format!("`--source` exceeds {MAX_TEXT_LEN} bytes"),
        ));
    }
    Ok(trimmed)
}

pub(super) fn validate_limit(limit: Option<&str>) -> Result<Option<&str>, Error> {
    let Some(raw) = limit else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(refused("invalid_limit", "`--limit` cannot be empty"));
    }
    if trimmed.len() > MAX_TEXT_LEN {
        return Err(refused(
            "invalid_limit",
            format!("`--limit` exceeds {MAX_TEXT_LEN} bytes"),
        ));
    }
    Ok(Some(trimmed))
}

pub(super) fn resolve_holder_for(
    version: GroupVersion,
    to: &str,
    roster: &[RosterSeat],
) -> Result<(GrantTargetKind, String), Error> {
    if !bounded_identifier(to) {
        return Err(refused(
            "unknown_seat",
            format!("invalid holder `{to}`; name a rank or a seat in the applied roster"),
        ));
    }
    if version.is_platoon() {
        if to == Rank::Private.as_str() {
            return Err(private_no_seat());
        }
        if matches!(to, ADMIRAL | GENERAL) {
            return Err(refused(
                "unknown_seat",
                format!(
                    "`{to}` is reserved and can never be a rank or a seat; name a seated rank \
                     (colonel, major, captain, lieutenant, sergeant) or a seat in the applied \
                     roster"
                ),
            ));
        }
        if version.is_seated_rank(to) {
            return Ok((GrantTargetKind::Rank, to.to_owned()));
        }
        if let Some(seat) = roster.iter().find(|seat| seat.name == to) {
            if seat.role == Rank::Private.as_str() {
                return Err(private_no_seat());
            }
            return Ok((GrantTargetKind::Seat, to.to_owned()));
        }
        return Err(refused(
            "unknown_seat",
            format!("`{to}` is neither a known rank nor a seat in the applied roster"),
        ));
    }
    if let Some(role) = Role::from_wire(to) {
        return Ok((GrantTargetKind::Rank, role.as_str().to_owned()));
    }
    if roster.iter().any(|seat| seat.name == to) {
        return Ok((GrantTargetKind::Seat, to.to_owned()));
    }
    Err(refused(
        "unknown_seat",
        format!("`{to}` is neither a known rank nor a seat in the applied roster"),
    ))
}

pub(super) fn private_no_seat() -> Error {
    refused(
        "private_no_seat",
        "private subagents hold no Formation seat, mailbox, grant or independent assignment",
    )
}

/// The seat that recorded an entry in the operator's name, or none when the operator entered it.
pub(super) fn relayed_by(entered_by: Option<&str>) -> Option<&str> {
    entered_by.filter(|name| !matches!(*name, ADMIRAL | GENERAL))
}

pub(super) fn is_self_entered(grant: &GrantRecord, roster: &[RosterSeat]) -> bool {
    if grant.effect != GrantEffect::Grant || grant.origin == GrantOrigin::HouseFile {
        return false;
    }
    let Some(entered_by) = relayed_by(grant.entered_by.as_deref()) else {
        return false;
    };
    match grant.target_kind {
        GrantTargetKind::Seat => grant.target == entered_by,
        GrantTargetKind::Rank => roster
            .iter()
            .find(|seat| seat.name == entered_by)
            .is_some_and(|seat| seat.role == grant.target),
    }
}

/// Resolve where a seat's authority reaches under `version`.
///
/// In legacy rooms a room's only chief serves the whole room while multi-chief rooms confine each
/// chief to its division. In platoon command the sole colonel serves the whole group, each
/// company captain is confined to the workspaces of platoons currently reporting to it (so moving
/// a platoon out immediately drops that platoon from the former parent's reach), lieutenants and
/// sergeants are confined to their assigned platoon workspaces, and privates reach nothing.
pub(super) fn reach_for<'a>(
    version: GroupVersion,
    seat: &'a RosterSeat,
    roster: &GrantRoster<'a>,
) -> Reach<'a> {
    match version {
        GroupVersion::Legacy => {
            if seat.role != Role::Chief.as_str() {
                let assigned = assigned_workspaces(seat);
                return if assigned.is_empty() {
                    Reach::Room
                } else {
                    Reach::Workspaces(assigned)
                };
            }
            let chiefs = roster
                .seats
                .iter()
                .filter(|other| other.role == Role::Chief.as_str())
                .count();
            if chiefs <= 1 {
                return Reach::Room;
            }
            Reach::Division(subordinate_workspaces(seat, roster))
        }
        GroupVersion::Platoon => match seat.role.as_str() {
            "colonel" => {
                let colonels = roster
                    .current_seats()
                    .filter(|other| other.role == Rank::Colonel.as_str())
                    .count();
                if colonels <= 1 {
                    Reach::Room
                } else {
                    Reach::Division(subordinate_workspaces(seat, roster))
                }
            }
            "captain" => Reach::Division(subordinate_workspaces(seat, roster)),
            "lieutenant" | "sergeant" => Reach::Workspaces(assigned_workspaces(seat)),
            "major" => {
                let assigned = assigned_workspaces(seat);
                if assigned.is_empty() {
                    Reach::Room
                } else {
                    Reach::Workspaces(assigned)
                }
            }
            _ => Reach::Division(BTreeSet::new()),
        },
    }
}

fn subordinate_workspaces<'a>(seat: &'a RosterSeat, roster: &GrantRoster<'a>) -> BTreeSet<&'a str> {
    roster
        .current_seats()
        .filter(|other| {
            other.name != seat.name && chain(roster.seats, other).any(|name| name == seat.name)
        })
        .flat_map(assigned_workspaces)
        .filter(|workspace| *workspace != ALL_WORKSPACES)
        .collect()
}

/// The workspaces `seat` is assigned, borrowed: the set `RosterSeat::assigned_workspaces`
/// lists, in name order.
fn assigned_workspaces(seat: &RosterSeat) -> BTreeSet<&str> {
    seat.assigned_workspace_names().collect()
}

#[cfg(test)]
pub(super) fn effective_for_seat(
    seat: &RosterSeat,
    roster: &[RosterSeat],
    grants: &[GrantRecord],
    catalog: &[ClassSpec<'_>],
) -> EffectiveSeat {
    effective_for_seat_for(
        GroupVersion::Legacy,
        seat,
        &GrantRoster::legacy(roster),
        grants,
        catalog,
    )
}

pub(super) fn effective_for_seat_for(
    version: GroupVersion,
    seat: &RosterSeat,
    roster: &GrantRoster<'_>,
    grants: &[GrantRecord],
    catalog: &[ClassSpec<'_>],
) -> EffectiveSeat {
    if roster.is_retired(&seat.name)
        || (version.is_platoon() && seat.role == Rank::Private.as_str())
    {
        return EffectiveSeat::empty(seat);
    }
    let reach = reach_for(version, seat, roster);
    let base_workspaces: Vec<&str> = match &reach {
        Reach::Room => vec![ALL_WORKSPACES],
        Reach::Workspaces(own) => own.iter().copied().collect(),
        Reach::Division(staffed) => staffed.iter().copied().collect(),
    };
    let mut class_names: Vec<&str> = catalog.iter().map(|spec| spec.name).collect();
    let mut extra_classes = BTreeSet::new();
    for grant in grants {
        if grant.revoked_at.is_none() && !class_names.contains(&grant.class.as_str()) {
            extra_classes.insert(grant.class.as_str());
        }
    }
    class_names.extend(extra_classes);

    let mut settles = Vec::new();
    let mut withheld = Vec::new();

    for class_name in class_names {
        let mut workspaces = base_workspaces.clone();
        let mut extra_workspaces = BTreeSet::new();
        for grant in grants {
            if grant.revoked_at.is_some() || grant.class != class_name {
                continue;
            }
            if grant.workspace == ALL_WORKSPACES
                || base_workspaces.contains(&grant.workspace.as_str())
            {
                continue;
            }
            let applies_extra = match grant.target_kind {
                GrantTargetKind::Seat => {
                    !matches!(reach, Reach::Division(_)) && grant.target == seat.name
                }
                GrantTargetKind::Rank => {
                    !matches!(reach, Reach::Workspaces(_) | Reach::Division(_))
                        && grant.target == seat.role
                }
            };
            if applies_extra {
                extra_workspaces.insert(grant.workspace.as_str());
            }
        }
        workspaces.extend(extra_workspaces);

        for workspace in workspaces {
            let Some(winner) = evaluate_in(
                version, seat, &reach, class_name, workspace, roster, grants, catalog,
            ) else {
                continue;
            };
            match winner.effect {
                GrantEffect::Grant => settles.push(winner),
                GrantEffect::Withhold => withheld.push(winner),
            }
        }
    }

    EffectiveSeat {
        seat: seat.name.clone(),
        role: seat.role.clone(),
        workspace: seat.workspace.clone(),
        settles,
        withheld,
    }
}

/// The entry that decides whether `seat` settles `class` in `query_workspace`, if any.
#[cfg(test)]
pub(super) fn evaluate_one(
    seat: &RosterSeat,
    class: &str,
    query_workspace: &str,
    roster: &[RosterSeat],
    grants: &[GrantRecord],
    catalog: &[ClassSpec<'_>],
) -> Option<EffectiveEntry> {
    evaluate_one_for(
        GroupVersion::Legacy,
        seat,
        class,
        query_workspace,
        &GrantRoster::legacy(roster),
        grants,
        catalog,
    )
}

/// The entry that decides whether `seat` settles `class` in `query_workspace` under `version`.
pub(super) fn evaluate_one_for(
    version: GroupVersion,
    seat: &RosterSeat,
    class: &str,
    query_workspace: &str,
    roster: &GrantRoster<'_>,
    grants: &[GrantRecord],
    catalog: &[ClassSpec<'_>],
) -> Option<EffectiveEntry> {
    let reach = reach_for(version, seat, roster);
    evaluate_in(
        version,
        seat,
        &reach,
        class,
        query_workspace,
        roster,
        grants,
        catalog,
    )
}

#[allow(clippy::too_many_arguments)]
fn evaluate_in(
    version: GroupVersion,
    seat: &RosterSeat,
    reach: &Reach<'_>,
    class: &str,
    query_workspace: &str,
    roster: &GrantRoster<'_>,
    grants: &[GrantRecord],
    catalog: &[ClassSpec<'_>],
) -> Option<EffectiveEntry> {
    if version.is_platoon() && seat.role == Rank::Private.as_str() {
        return None;
    }
    if matches!(reach, Reach::Division(_)) && !reach.covers(query_workspace) {
        return None;
    }
    let mut best: Option<(Precedence, EffectiveEntry)> = None;

    if let Some(spec) = catalog.iter().find(|entry| entry.name == class)
        && holds_catalog_default(
            version,
            seat,
            reach,
            spec.default_holder,
            query_workspace,
            roster,
        )
    {
        let precedence = Precedence {
            target_rank: 1,
            workspace_rank: 1,
            origin_rank: 1,
            entered_at: i64::MIN,
            entered_at_ns: 0,
            effect_rank: 1,
            id: 0,
        };
        best = Some((
            precedence,
            EffectiveEntry {
                class: class.to_owned(),
                workspace: query_workspace.to_owned(),
                scope: query_workspace.to_owned(),
                origin: GrantOrigin::Catalog,
                effect: GrantEffect::Grant,
                grant_id: None,
                limit: None,
                self_entered: false,
                relayed_by: None,
            },
        ));
    }

    for grant in grants {
        if !grant_matches(grant, seat, reach, class, query_workspace) {
            continue;
        }
        let precedence = grant_precedence(grant);
        let replace = best
            .as_ref()
            .is_none_or(|(current, _)| precedence > *current);
        if replace {
            best = Some((
                precedence,
                EffectiveEntry {
                    class: class.to_owned(),
                    workspace: query_workspace.to_owned(),
                    scope: grant.workspace.clone(),
                    origin: grant.origin,
                    effect: grant.effect,
                    grant_id: Some(grant.id),
                    limit: grant.limit.clone(),
                    self_entered: is_self_entered(grant, roster.seats),
                    relayed_by: relayed_by(grant.entered_by.as_deref()).map(str::to_owned),
                },
            ));
        }
    }

    best.map(|(_, entry)| entry)
}

pub(super) fn check_refusal<'a>(
    version: GroupVersion,
    seat: &RosterSeat,
    class: &str,
    query_workspace: &str,
    spec: Option<&ClassSpec<'_>>,
    winner: Option<&EffectiveEntry>,
    holders: impl Iterator<Item = &'a RosterSeat>,
) -> Error {
    let names: Vec<_> = holders.map(|holder| holder.name.as_str()).collect();
    let default = spec.map_or("nobody", |spec| spec.default_holder.label_for(version));
    let holder = if names.is_empty() {
        format!("default holder: {default}")
    } else {
        format!("current holders: {}", names.join(", "))
    };
    let withhold = winner
        .filter(|entry| entry.effect == GrantEffect::Withhold)
        .and_then(|entry| entry.grant_id)
        .map_or_else(String::new, |id| format!("withheld by {id}; "));
    refused(
        "not_authorized",
        format!(
            "seat `{}` does not hold `{class}` for workspace `{query_workspace}` \
             ({withhold}{holder})",
            seat.name
        ),
    )
}

pub(super) fn format_change_mail(
    seat: &str,
    action: &str,
    grant: &GrantRecord,
    self_entered: bool,
    after: &EffectiveSeat,
) -> String {
    let mut lines = Vec::new();
    let mut header = format!(
        "Authority changed ({action} #{}): {} {} for {} on workspace {}",
        grant.id,
        grant.effect.as_str(),
        grant.class,
        grant.target,
        grant.workspace
    );
    if let Some(seat) = relayed_by(grant.entered_by.as_deref()) {
        header.push_str(&format!(", entered for the general, relayed by {seat}"));
    }
    if self_entered {
        header.push_str(" (self-entered)");
    }
    lines.push(header);
    if let Some(limit) = &grant.limit {
        lines.push(format!("Limit: {}", super::binding::escape_control(limit)));
    }
    lines.extend(settle_lines(seat, after));
    lines.join("\n")
}

pub(super) fn format_load_mail(
    seat: &str,
    entries: usize,
    classes: usize,
    after: &EffectiveSeat,
) -> String {
    let mut lines = vec![format!(
        "Authority changed (house grants file loaded): {entries} standing entries, \
         {classes} added classes"
    )];
    lines.extend(settle_lines(seat, after));
    lines.join("\n")
}

fn settle_lines(seat: &str, after: &EffectiveSeat) -> [String; 2] {
    let settles = if after.settles.is_empty() {
        "You now settle: none.".to_owned()
    } else {
        let summary = after
            .settles
            .iter()
            .map(|entry| format!("{} ({})", entry.class, entry.workspace))
            .collect::<Vec<_>>()
            .join(", ");
        format!("You now settle: {summary}.")
    };
    [
        settles,
        format!("Run `formation grant list --seat {seat}` for details."),
    ]
}

fn holds_catalog_default(
    version: GroupVersion,
    seat: &RosterSeat,
    reach: &Reach<'_>,
    holder: DefaultHolder,
    query_workspace: &str,
    roster: &GrantRoster<'_>,
) -> bool {
    match (version, holder) {
        (_, DefaultHolder::Admiral | DefaultHolder::Nobody) => false,
        (GroupVersion::Legacy, DefaultHolder::Role(role)) => {
            seat.role == role.as_str() && reach.covers(query_workspace)
        }
        (GroupVersion::Platoon, DefaultHolder::Role(Role::Chief)) => {
            seat.role == Rank::Colonel.as_str() && reach.covers(query_workspace)
        }
        (GroupVersion::Platoon, DefaultHolder::Role(Role::Captain)) => {
            seat.role == Rank::Lieutenant.as_str() && reach.covers(query_workspace)
        }
        (GroupVersion::Platoon, DefaultHolder::Role(_)) => false,
        (GroupVersion::Legacy, DefaultHolder::SergeantOrCaptain) => {
            if seat.role == Role::Sergeant.as_str() {
                reach.covers(query_workspace)
            } else if seat.role == Role::Captain.as_str() {
                if !assigned_workspaces(seat).contains(query_workspace) {
                    return false;
                }
                let has_sergeant = roster.seats.iter().any(|other| {
                    other.role == Role::Sergeant.as_str()
                        && (assigned_workspaces(other).contains(query_workspace)
                            || other.reports_to.as_deref() == Some(seat.name.as_str()))
                });
                !has_sergeant
            } else {
                false
            }
        }
        (GroupVersion::Platoon, DefaultHolder::SergeantOrCaptain) => {
            if seat.role == Rank::Sergeant.as_str() {
                reach.covers(query_workspace)
            } else if seat.role == Rank::Lieutenant.as_str() {
                if !assigned_workspaces(seat).contains(query_workspace) {
                    return false;
                }
                let has_sergeant = roster.current_seats().any(|other| {
                    other.role == Rank::Sergeant.as_str()
                        && (assigned_workspaces(other).contains(query_workspace)
                            || other.reports_to.as_deref() == Some(seat.name.as_str()))
                });
                !has_sergeant
            } else {
                false
            }
        }
    }
}

fn grant_matches(
    grant: &GrantRecord,
    seat: &RosterSeat,
    reach: &Reach<'_>,
    class: &str,
    query_workspace: &str,
) -> bool {
    if grant.revoked_at.is_some() || grant.class != class {
        return false;
    }
    match grant.target_kind {
        GrantTargetKind::Seat => {
            grant.target == seat.name
                && (grant.workspace == ALL_WORKSPACES || grant.workspace == query_workspace)
        }
        GrantTargetKind::Rank => {
            if grant.target != seat.role {
                return false;
            }
            reach.covers(query_workspace)
                && (grant.workspace == ALL_WORKSPACES || grant.workspace == query_workspace)
        }
    }
}

fn grant_precedence(grant: &GrantRecord) -> Precedence {
    Precedence {
        target_rank: match grant.target_kind {
            GrantTargetKind::Rank => 1,
            GrantTargetKind::Seat => 2,
        },
        workspace_rank: if grant.workspace == ALL_WORKSPACES {
            1
        } else {
            2
        },
        origin_rank: match grant.origin {
            GrantOrigin::Catalog => 1,
            GrantOrigin::HouseFile => 2,
            GrantOrigin::Room => 3,
        },
        entered_at: grant.entered_at,
        entered_at_ns: grant.entered_at_ns,
        effect_rank: match grant.effect {
            GrantEffect::Grant => 1,
            GrantEffect::Withhold => 2,
        },
        id: grant.id,
    }
}
