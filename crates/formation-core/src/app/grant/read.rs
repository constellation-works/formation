//! Grant and rule reads: lists, checks, effective authority and rule records.

use cw_base::Error;
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ADMIRAL, GENERAL, GrantLifetime, GrantRecord, GrantTargetKind, GroupLifecycle, HouseClass,
    rfc3339,
};
use formation_store::{GroupId, GroupSnapshot, HomeStore, RosterSeat, Snapshot, Store};

use super::guard::{
    GrantRoster, authorizing, find_roster_seat, listed_roster_snapshot,
    require_roster_group_snapshot, require_roster_snapshot, retired_target,
    validate_caller_group_snapshot, validate_caller_snapshot,
};
use super::write::grant_view;
use super::{
    ALL_WORKSPACES, EffectiveEntry, EffectiveSeat, GrantEffect, GrantView, ListQuery, Outcome,
    authority, binding, catalog, rule,
};
use crate::app::roster::catalog::GroupVersion;
use crate::composition::Caller;

/// Provenance of a recorded grant change. Missing actors on older rows stay unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribution {
    /// The operator wrote from a terminal.
    Terminal,
    /// A seat recorded the operator's direction.
    Relay,
    /// A store migration retired a standing grant.
    Migration,
    /// The store did not record an actor.
    Unknown,
}

impl Attribution {
    fn writer(actor: Option<&str>) -> Self {
        match actor {
            None => Self::Unknown,
            Some(GENERAL | ADMIRAL) => Self::Terminal,
            Some(_) => Self::Relay,
        }
    }

    fn removal(row: &GrantRecord) -> Self {
        // The legacy migration marker only identifies the retirement of standing grants.
        if row.revoked_by.as_deref() == Some("migration")
            && row.effect == GrantEffect::Grant
            && (row.lifetime == GrantLifetime::Standing
                || row.origin == super::GrantOrigin::HouseFile)
        {
            Self::Migration
        } else {
            Self::writer(row.revoked_by.as_deref())
        }
    }
}

/// One stored authority entry and the separate provenance of its removal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// How the entry was made.
    pub entered_via: Attribution,
    /// How the entry ended. Absent for an unrevoked entry.
    pub revoked_via: Option<Attribution>,
    /// Time of removal, when the stored timestamp can be rendered.
    pub revoked_at: Option<String>,
    /// Original removal marker or seat. Older records can lack this field.
    pub revoked_by: Option<String>,
    /// Original grant or withhold.
    pub grant: GrantView,
}

/// What `rule list` asks for.
#[derive(Clone, Copy)]
pub(super) struct RuleQuery<'a> {
    pub(super) seat: Option<&'a str>,
    pub(super) workspace: Option<&'a str>,
    pub(super) about: Option<&'a str>,
    pub(super) retired: bool,
    pub(super) relayed: bool,
}

pub(super) fn list_grants(
    store: &Store,
    caller: &Caller,
    query: ListQuery,
) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let version = GroupVersion::Legacy;
    let roster = listed_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    if query.history {
        return Ok(history(snapshot.grants().history()?, &roster));
    }
    let closed = snapshot.closure()?.is_some();
    let active = snapshot.grants().active()?;
    let house = snapshot.grants().house_classes()?;
    render_grant_list(
        version,
        &GrantRoster::new(&roster),
        active,
        house,
        closed,
        query,
    )
}

pub(super) fn list_grants_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    query: ListQuery,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    if query.history {
        return Ok(history(snapshot.grants().history()?, &roster));
    }
    let closed = matches!(snapshot.record().lifecycle, GroupLifecycle::Closed(_));
    let active = snapshot.grants().active()?;
    let house = snapshot.grants().house_classes()?;
    let roster = GrantRoster::group(&roster, &snapshot)?;
    render_grant_list(version, &roster, active, house, closed, query)
}

fn history(records: Vec<GrantRecord>, roster: &[RosterSeat]) -> Outcome {
    Outcome::History(
        records
            .into_iter()
            .map(|mut row| {
                row.entered_by = row.entered_by.filter(|name| !name.trim().is_empty());
                row.revoked_by = row.revoked_by.filter(|name| !name.trim().is_empty());
                let self_entered = rule::is_self_entered(&row, roster);
                HistoryEntry {
                    entered_via: Attribution::writer(row.entered_by.as_deref()),
                    revoked_via: row.revoked_at.map(|_| Attribution::removal(&row)),
                    revoked_at: row.revoked_at.and_then(rfc3339),
                    revoked_by: row.revoked_at.and(row.revoked_by.take()),
                    grant: grant_view(row, self_entered),
                }
            })
            .collect(),
    )
}

fn render_grant_list(
    version: GroupVersion,
    roster: &GrantRoster<'_>,
    active: Vec<GrantRecord>,
    house: Vec<HouseClass>,
    closed: bool,
    query: ListQuery,
) -> Result<Outcome, Error> {
    if query.is_authority_view() {
        let grants = authorizing(active, closed);
        let classes = catalog::with_house(&house);
        return authority::authority_list_for(version, roster, &grants, &classes, query)
            .map(Outcome::AuthorityList);
    }
    if let Some(seat_name) = query.seat.as_deref() {
        if version.is_platoon() && seat_name == Rank::Private.as_str() {
            return Err(rule::private_no_seat());
        }
        let roster_seat = find_roster_seat(roster.seats, seat_name)?;
        if roster.is_retired(seat_name) {
            return Ok(Outcome::SeatList(EffectiveSeat::empty(roster_seat)));
        }
        let grants = authorizing(active, closed);
        let classes = catalog::with_house(&house);
        Ok(Outcome::SeatList(rule::effective_for_seat_for(
            version,
            roster_seat,
            roster.seats,
            &grants,
            &classes,
        )))
    } else {
        let views = active
            .into_iter()
            .filter(|record| {
                record.target_kind != GrantTargetKind::Seat || !roster.is_retired(&record.target)
            })
            .map(|record| {
                let self_entered = rule::is_self_entered(&record, roster.seats);
                grant_view(record, self_entered)
            })
            .filter(|view| !query.relayed || view.relayed_by().is_some())
            .collect();
        Ok(Outcome::RoomList(views))
    }
}

pub(in crate::app) fn effective_seat(
    snapshot: &Snapshot,
    seat: &RosterSeat,
    roster: &[RosterSeat],
) -> Result<EffectiveSeat, Error> {
    let version = GroupVersion::Legacy;
    let grants = authorizing(snapshot.grants().active()?, snapshot.closure()?.is_some());
    let house = snapshot.grants().house_classes()?;
    let classes = catalog::with_house(&house);
    Ok(rule::effective_for_seat_for(
        version, seat, roster, &grants, &classes,
    ))
}

pub(in crate::app) fn active_rule_count(
    snapshot: &Snapshot,
    seat: &RosterSeat,
) -> Result<usize, Error> {
    let version = GroupVersion::Legacy;
    let records = snapshot.rules().active()?;
    Ok(
        binding::seat_rules_for(version, seat, &records, None, None, false)
            .all_rules()
            .len(),
    )
}

pub(in crate::app) fn effective_seat_group(
    snapshot: &GroupSnapshot<'_>,
    seat: &RosterSeat,
    roster: &[RosterSeat],
) -> Result<EffectiveSeat, Error> {
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let closed = matches!(snapshot.record().lifecycle, GroupLifecycle::Closed(_));
    let grants = authorizing(snapshot.grants().active()?, closed);
    let house = snapshot.grants().house_classes()?;
    let classes = catalog::with_house(&house);
    Ok(rule::effective_for_seat_for(
        version, seat, roster, &grants, &classes,
    ))
}

pub(in crate::app) fn active_rule_count_group(
    snapshot: &GroupSnapshot<'_>,
    seat: &RosterSeat,
) -> Result<usize, Error> {
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let records = snapshot.rules().active()?;
    Ok(
        binding::seat_rules_for(version, seat, &records, None, None, false)
            .all_rules()
            .len(),
    )
}

pub(super) fn check_grant(
    store: &Store,
    caller: &Caller,
    seat: &str,
    class: &str,
    workspace: Option<&str>,
) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let version = GroupVersion::Legacy;
    let roster = require_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let grants = authorizing(snapshot.grants().active()?, snapshot.closure()?.is_some());
    let house = snapshot.grants().house_classes()?;
    run_check_grant(
        version,
        &GrantRoster::new(&roster),
        &grants,
        &house,
        seat,
        class,
        workspace,
    )
}

pub(super) fn check_grant_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    seat: &str,
    class: &str,
    workspace: Option<&str>,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let roster = GrantRoster::group(&roster, &snapshot)?;
    if roster.is_retired(seat) {
        return Err(retired_target(seat, group));
    }
    let closed = matches!(snapshot.record().lifecycle, GroupLifecycle::Closed(_));
    let grants = authorizing(snapshot.grants().active()?, closed);
    let house = snapshot.grants().house_classes()?;
    run_check_grant(version, &roster, &grants, &house, seat, class, workspace)
}

fn run_check_grant(
    version: GroupVersion,
    roster: &GrantRoster<'_>,
    grants: &[GrantRecord],
    house: &[HouseClass],
    seat: &str,
    class: &str,
    workspace: Option<&str>,
) -> Result<Outcome, Error> {
    if version.is_platoon() && seat == Rank::Private.as_str() {
        return Err(rule::private_no_seat());
    }
    let roster_seat = find_roster_seat(roster.seats, seat)?;
    let assigned = roster_seat.assigned_workspaces();
    let workspace = match workspace {
        Some(value) => rule::validate_workspace(value)?,
        None => assigned.first().map_or(ALL_WORKSPACES, String::as_str),
    };
    let entry = check_authority(
        version,
        roster_seat,
        class,
        workspace,
        roster,
        grants,
        house,
    )?;
    Ok(Outcome::Checked {
        seat: roster_seat.name.clone(),
        role: roster_seat.role.clone(),
        entry,
    })
}

pub(super) fn list_rules(
    store: &Store,
    room: &str,
    caller: &Caller,
    query: RuleQuery<'_>,
) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let version = GroupVersion::Legacy;
    let roster = listed_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let workspace = query.workspace.map(rule::validate_workspace).transpose()?;
    let query = RuleQuery { workspace, ..query };
    let records = if query.retired {
        snapshot.rules().retired()?
    } else {
        snapshot.rules().active()?
    };
    render_rule_list(room, version, &roster, records, query)
}

pub(super) fn list_rules_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    query: RuleQuery<'_>,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let version = GroupVersion::from_format(snapshot.record().format_version);
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let workspace = query.workspace.map(rule::validate_workspace).transpose()?;
    let query = RuleQuery { workspace, ..query };
    let records = if query.retired {
        snapshot.rules().retired()?
    } else {
        snapshot.rules().active()?
    };
    render_rule_list(group.as_str(), version, &roster, records, query)
}

fn render_rule_list(
    group: &str,
    version: GroupVersion,
    roster: &[RosterSeat],
    records: Vec<formation_store::contract::RuleRecord>,
    query: RuleQuery<'_>,
) -> Result<Outcome, Error> {
    let RuleQuery {
        seat,
        workspace,
        about,
        retired,
        relayed,
    } = query;
    if let Some(seat_name) = seat {
        if version.is_platoon() && seat_name == Rank::Private.as_str() {
            return Err(rule::private_no_seat());
        }
        let roster_seat = find_roster_seat(roster, seat_name)?;
        let list =
            binding::seat_rules_for(version, roster_seat, &records, workspace, about, retired);
        Ok(Outcome::RuleSeatList {
            group: group.to_owned(),
            list,
        })
    } else {
        let mut rules = binding::filter_room_rules(records, workspace, about);
        if relayed {
            rules.retain(|rule| {
                rule.relayed_by().is_some() || rule.retirement_relayed_by().is_some()
            });
        }
        Ok(Outcome::RuleRoomList {
            group: group.to_owned(),
            rules,
            retired,
        })
    }
}

pub(super) fn show_rule(store: &Store, caller: &Caller, id: &str) -> Result<Outcome, Error> {
    let snapshot = store.read_compat()?;
    let roster = listed_roster_snapshot(&snapshot)?;
    validate_caller_snapshot(&snapshot, caller, &roster)?;
    let record = snapshot.rules().get(id)?.ok_or_else(|| {
        rule::refused(
            "unknown_rule",
            format!("no rule `{id}` in this group; run `formation rule list` to see ids"),
        )
    })?;
    Ok(Outcome::RuleShown(binding::rule_view(record)))
}

pub(super) fn show_rule_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    id: &str,
) -> Result<Outcome, Error> {
    let home_snap = home.read()?;
    let snapshot = home_snap.group(group)?;
    let roster = require_roster_group_snapshot(&snapshot)?;
    validate_caller_group_snapshot(&snapshot, caller, &roster)?;
    let record = snapshot.rules().get(id)?.ok_or_else(|| {
        rule::refused(
            "unknown_rule",
            format!("no rule `{id}` in this group; run `formation rule list` to see ids"),
        )
    })?;
    Ok(Outcome::RuleShown(binding::rule_view(record)))
}

pub(in crate::app) fn check_authority_for(
    version: GroupVersion,
    seat: &RosterSeat,
    class: &str,
    workspace: &str,
    roster: &[RosterSeat],
    grants: &[GrantRecord],
    house: &[HouseClass],
) -> Result<EffectiveEntry, Error> {
    check_authority(
        version,
        seat,
        class,
        workspace,
        &GrantRoster::new(roster),
        grants,
        house,
    )
}

fn check_authority(
    version: GroupVersion,
    seat: &RosterSeat,
    class: &str,
    workspace: &str,
    roster: &GrantRoster<'_>,
    grants: &[GrantRecord],
    house: &[HouseClass],
) -> Result<EffectiveEntry, Error> {
    if version.is_platoon() && seat.role == Rank::Private.as_str() {
        return Err(rule::private_no_seat());
    }
    let classes = catalog::with_house(house);
    let spec = rule::validate_class_for_check(class, &classes, grants)?;
    let winner = rule::evaluate_one_for(
        version,
        seat,
        class,
        workspace,
        roster.seats,
        grants,
        &classes,
    );
    match winner {
        Some(entry) if entry.effect == GrantEffect::Grant => Ok(entry),
        other => {
            let holders = roster.current_seats().filter(|candidate| {
                rule::evaluate_one_for(
                    version,
                    candidate,
                    class,
                    workspace,
                    roster.seats,
                    grants,
                    &classes,
                )
                .is_some_and(|entry| entry.effect == GrantEffect::Grant)
            });
            Err(rule::check_refusal(
                version,
                seat,
                class,
                workspace,
                spec,
                other.as_ref(),
                holders,
            ))
        }
    }
}

pub(in crate::app) fn validate_class(
    class: &str,
    grants: &[GrantRecord],
    house: &[HouseClass],
) -> Result<(), Error> {
    let classes = catalog::with_house(house);
    rule::validate_class_for_check(class, &classes, grants).map(|_| ())
}
