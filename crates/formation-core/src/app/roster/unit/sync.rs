use super::{
    BTreeMap, BTreeSet, Error, ExpandedPlan, ExpandedPrivate, ExpandedUnit, Failure, GroupTx,
    GroupUnitPrivateRecord, GroupUnitRecord, HashSet, NewGroupUnit, NewGroupUnitPrivate,
    PrivateStatus, UnitKind, UpdateGroupUnit, UpdateGroupUnitPrivate, mode,
};

/// Seed `group_unit` and `group_unit_private` from an expanded opening plan inside a group write
/// transaction. Safe to call on group opening or lazily on first unit write.
pub(crate) fn seed_units_from_expanded(
    group: &GroupTx<'_>,
    expanded: &ExpandedPlan,
    at: i64,
    actor: Option<&str>,
) -> Result<(), Error> {
    let existing: HashSet<String> = group
        .units()?
        .into_iter()
        .map(|unit| unit.unit_id)
        .collect();
    let existing_privates: HashSet<String> = group
        .unit_privates(None)?
        .into_iter()
        .map(|helper| helper.private_id)
        .collect();
    let repo_by_unit = repo_map(expanded);

    for unit in &expanded.units {
        if existing.contains(&unit.id) {
            continue;
        }
        let repo = resolved_unit_repo(unit, &repo_by_unit);
        group.insert_unit(&NewGroupUnit {
            unit_id: &unit.id,
            kind: unit.kind,
            parent_id: unit.parent.as_deref(),
            commander_seat: unit.commander_seat.as_deref(),
            repo,
            provider: unit.provider.as_deref(),
            mode: unit.mode,
            scopes: &[],
            worktree: None,
            reason: None,
            exit_condition: None,
            via_seat: None,
            request_id: None,
            temporary: false,
            created_at: at,
            created_by: actor,
        })?;
    }

    for unit in &expanded.units {
        for helper in &unit.privates {
            if existing_privates.contains(&helper.id) {
                continue;
            }
            group.insert_unit_private(&NewGroupUnitPrivate {
                private_id: &helper.id,
                squad_id: &helper.squad,
                platoon_id: &helper.platoon,
                reports_to: &helper.reports_to,
                provider: &helper.provider,
                model: helper.model.as_deref(),
                effort: helper.effort.as_deref(),
                created_at: at,
            })?;
        }
    }
    Ok(())
}

/// Return unit and private helper IDs whose plan-owned fields changed between two plans.
pub(crate) fn unit_diff_ids(previous: &ExpandedPlan, proposed: &ExpandedPlan) -> Vec<String> {
    let prev_repos = repo_map(previous);
    let prop_repos = repo_map(proposed);
    let prev_units: BTreeMap<&str, &ExpandedUnit> = previous
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();
    let prop_units: BTreeMap<&str, &ExpandedUnit> = proposed
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();
    let mut changed = BTreeSet::new();

    for (id, next) in &prop_units {
        let next_key = (
            next.kind,
            next.parent.as_deref(),
            next.commander_seat.as_deref(),
            resolved_unit_repo(next, &prop_repos),
            next.provider.as_deref(),
            next.mode,
        );
        match prev_units.get(id) {
            None => {
                changed.insert((*id).to_owned());
            }
            Some(old) => {
                let old_key = (
                    old.kind,
                    old.parent.as_deref(),
                    old.commander_seat.as_deref(),
                    resolved_unit_repo(old, &prev_repos),
                    old.provider.as_deref(),
                    old.mode,
                );
                if old_key != next_key {
                    changed.insert((*id).to_owned());
                }
            }
        }
    }
    for id in prev_units.keys() {
        if !prop_units.contains_key(id) {
            changed.insert((*id).to_owned());
        }
    }

    let prev_privates: BTreeMap<&str, &ExpandedPrivate> = previous
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| (helper.id.as_str(), helper))
        .collect();
    let prop_privates: BTreeMap<&str, &ExpandedPrivate> = proposed
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| (helper.id.as_str(), helper))
        .collect();

    for (id, next) in &prop_privates {
        match prev_privates.get(id) {
            None => {
                changed.insert((*id).to_owned());
            }
            Some(old) if old != next => {
                changed.insert((*id).to_owned());
            }
            Some(_) => {}
        }
    }
    for id in prev_privates.keys() {
        if !prop_privates.contains_key(id) {
            changed.insert((*id).to_owned());
        }
    }

    changed.into_iter().collect()
}

fn active_commanders_in_proposed<'a>(
    proposed: &'a ExpandedPlan,
    existing_units: &BTreeMap<&str, &GroupUnitRecord>,
) -> BTreeMap<&'a str, &'a str> {
    let mut commanders = BTreeMap::new();
    for unit in &proposed.units {
        if existing_units
            .get(unit.id.as_str())
            .is_some_and(|row| row.retired_at.is_some())
        {
            continue;
        }
        if let Some(seat) = unit.commander_seat.as_deref() {
            commanders.entry(seat).or_insert(unit.id.as_str());
        }
    }
    commanders
}

fn retained_commander_error(retained_unit: &str, seat: &str, target_unit: &str) -> Failure {
    Failure::Refused(
        "membership_lifecycle",
        format!(
            "cannot move commander {seat} from unit {retained_unit} to unit {target_unit}: \
             {retained_unit} must be retained because a child unit, private helper, or seat \
             history still references it; choose a different commander for {target_unit}"
        ),
    )
}

/// Refuse a plan that assigns an active unit's commander seat to a seat still held by an active
/// unit that stays retained in `group_unit` outside the proposed plan — either because
/// `delete_planned_unit` would retain it during this apply or because an earlier apply retained it
/// without removing its row.
pub(crate) fn guard_retained_commanders(
    previous: &ExpandedPlan,
    proposed: &ExpandedPlan,
    existing_units: &[GroupUnitRecord],
    existing_privates: &[GroupUnitPrivateRecord],
    has_seat_row: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    if existing_units.is_empty() {
        return Ok(());
    }
    let units_by_id: BTreeMap<&str, &GroupUnitRecord> = existing_units
        .iter()
        .map(|unit| (unit.unit_id.as_str(), unit))
        .collect();
    let proposed_active_commanders = active_commanders_in_proposed(proposed, &units_by_id);
    if proposed_active_commanders.is_empty() {
        return Ok(());
    }
    let prev_unit_ids: HashSet<&str> = previous.units.iter().map(|unit| unit.id.as_str()).collect();
    let prop_units: BTreeMap<&str, &ExpandedUnit> = proposed
        .units
        .iter()
        .map(|unit| (unit.id.as_str(), unit))
        .collect();

    let removing_unit_ids: BTreeSet<&str> = prev_unit_ids
        .into_iter()
        .filter(|id| {
            !prop_units.contains_key(id)
                && units_by_id
                    .get(id)
                    .is_some_and(|row| row.retired_at.is_none())
        })
        .collect();

    // Track units that remain in `group_unit` after `sync_units_from_expanded` Steps 1-3:
    // anything not being removed (retired, kept in proposed, or previously retained/out-of-plan),
    // plus removing units blocked by a `group_seat` row or a non-active (reconciled) private.
    let mut retained: HashSet<&str> = existing_units
        .iter()
        .map(|unit| unit.unit_id.as_str())
        .filter(|id| !removing_unit_ids.contains(id))
        .collect();
    if !removing_unit_ids.is_empty() {
        let mut parent_of: BTreeMap<&str, &str> = BTreeMap::new();
        for unit in existing_units {
            // Step 1 updates `parent_id` on active units kept in the proposed plan; retired,
            // out-of-plan, and removed units keep their stored `parent_id`.
            let effective_parent = if unit.retired_at.is_none() {
                match prop_units.get(unit.unit_id.as_str()) {
                    Some(next) => next.parent.as_deref(),
                    None => unit.parent_id.as_deref(),
                }
            } else {
                unit.parent_id.as_deref()
            };
            if let Some(parent_id) = effective_parent
                && removing_unit_ids.contains(parent_id)
            {
                parent_of.insert(unit.unit_id.as_str(), parent_id);
            }
        }

        let mut queue: Vec<&str> = retained.iter().copied().collect();
        for id in &removing_unit_ids {
            let Some(unit) = units_by_id.get(id) else {
                continue;
            };
            if unit.commander_seat.as_deref().is_some_and(&has_seat_row) && retained.insert(id) {
                queue.push(id);
            }
        }
        for helper in existing_privates {
            if helper.status != PrivateStatus::Active
                && removing_unit_ids.contains(helper.squad_id.as_str())
                && retained.insert(helper.squad_id.as_str())
            {
                queue.push(helper.squad_id.as_str());
            }
        }
        // Propagate retention upward along effective parent pointers.
        while let Some(child_id) = queue.pop() {
            if let Some(&parent_id) = parent_of.get(child_id)
                && retained.insert(parent_id)
            {
                queue.push(parent_id);
            }
        }
    }

    for (&unit_id, &unit) in &units_by_id {
        if unit.retired_at.is_some()
            || prop_units.contains_key(unit_id)
            || !retained.contains(unit_id)
        {
            continue;
        }
        if let Some(seat) = unit.commander_seat.as_deref()
            && let Some(&target_unit) = proposed_active_commanders.get(seat)
        {
            return Err(retained_commander_error(unit_id, seat, target_unit).into());
        }
    }
    Ok(())
}

/// Reconcile `group_unit` and `group_unit_private` against an applied plan change.
///
/// Inserts newly added units and privates, updates plan-owned fields on active units and active
/// privates, and deletes unjoined active units and active privates removed from the plan. Retired
/// units (`retired_at IS NOT NULL`) and reconciled privates (`status = 'reconciled'`) are always
/// preserved untouched.
pub(crate) fn sync_units_from_expanded(
    group: &GroupTx<'_>,
    previous: &ExpandedPlan,
    proposed: &ExpandedPlan,
    at: i64,
    actor: Option<&str>,
) -> Result<(), Error> {
    let existing_units: BTreeMap<String, GroupUnitRecord> = group
        .units()?
        .into_iter()
        .map(|unit| (unit.unit_id.clone(), unit))
        .collect();
    let existing_privates: BTreeMap<String, GroupUnitPrivateRecord> = group
        .unit_privates(None)?
        .into_iter()
        .map(|helper| (helper.private_id.clone(), helper))
        .collect();
    let units_by_id: BTreeMap<&str, &GroupUnitRecord> = existing_units
        .iter()
        .map(|(id, unit)| (id.as_str(), unit))
        .collect();
    let proposed_active_commanders = active_commanders_in_proposed(proposed, &units_by_id);
    let repo_by_unit = repo_map(proposed);

    let prev_unit_ids: HashSet<&str> = previous.units.iter().map(|unit| unit.id.as_str()).collect();
    let prop_unit_ids: HashSet<&str> = proposed.units.iter().map(|unit| unit.id.as_str()).collect();
    let prev_private_ids: HashSet<&str> = previous
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| helper.id.as_str())
        .collect();
    let prop_private_squads: BTreeMap<&str, &str> = proposed
        .units
        .iter()
        .flat_map(|unit| unit.privates.iter())
        .map(|helper| (helper.id.as_str(), helper.squad.as_str()))
        .collect();

    let removing_unit_ids: HashSet<&str> = prev_unit_ids
        .difference(&prop_unit_ids)
        .copied()
        .filter(|id| {
            existing_units
                .get(*id)
                .is_some_and(|row| row.retired_at.is_none())
        })
        .collect();

    for existing in existing_units
        .values()
        .filter(|unit| unit.retired_at.is_none())
    {
        let proposed_unit = proposed
            .units
            .iter()
            .find(|unit| unit.id == existing.unit_id);
        if proposed_unit.is_none_or(|unit| {
            unit.mode != existing.mode
                || unit.commander_seat != existing.commander_seat
                || unit.parent != existing.parent_id
        }) {
            let platoon = existing
                .parent_id
                .as_deref()
                .filter(|_| existing.kind == UnitKind::Squad)
                .unwrap_or(&existing.unit_id);
            mode::guard_pending(group, platoon)?;
        }
    }
    // 1. Insert new units and update changed plan-owned fields on active units.
    for unit in &proposed.units {
        let repo = resolved_unit_repo(unit, &repo_by_unit);
        match existing_units.get(&unit.id) {
            None => {
                group.insert_unit(&NewGroupUnit {
                    unit_id: &unit.id,
                    kind: unit.kind,
                    parent_id: unit.parent.as_deref(),
                    commander_seat: unit.commander_seat.as_deref(),
                    repo,
                    provider: unit.provider.as_deref(),
                    mode: unit.mode,
                    scopes: &[],
                    worktree: None,
                    reason: None,
                    exit_condition: None,
                    via_seat: None,
                    request_id: None,
                    temporary: false,
                    created_at: at,
                    created_by: actor,
                })?;
            }
            Some(existing) if existing.retired_at.is_some() => continue,
            Some(existing) => {
                let changed = existing.kind != unit.kind
                    || existing.parent_id.as_deref() != unit.parent.as_deref()
                    || existing.commander_seat.as_deref() != unit.commander_seat.as_deref()
                    || existing.repo.as_deref() != repo
                    || existing.provider.as_deref() != unit.provider.as_deref()
                    || existing.mode != unit.mode;
                if changed {
                    let _ = group.update_unit(&UpdateGroupUnit {
                        unit_id: &unit.id,
                        kind: unit.kind,
                        parent_id: unit.parent.as_deref(),
                        commander_seat: unit.commander_seat.as_deref(),
                        repo,
                        provider: unit.provider.as_deref(),
                        mode: unit.mode,
                    })?;
                }
            }
        }
    }

    // 2. Delete active privates removed from the plan, belonging to removed active squads, or
    // moved from a removed active squad to a retired squad (which Step 3 will not reactivate)
    // before deleting units so foreign keys stay satisfied. Reconciled privates are preserved.
    for helper in existing_privates.values() {
        if helper.status != PrivateStatus::Active {
            continue;
        }
        let id = helper.private_id.as_str();
        let moved_to_retired = prop_private_squads.get(id).is_some_and(|squad| {
            existing_units
                .get(*squad)
                .is_some_and(|row| row.retired_at.is_some())
        });
        if prop_private_squads.contains_key(id)
            && !(moved_to_retired && removing_unit_ids.contains(helper.squad_id.as_str()))
        {
            continue;
        }
        if prev_private_ids.contains(id) || removing_unit_ids.contains(helper.squad_id.as_str()) {
            let _ = group.delete_active_unit_private(id)?;
        }
    }

    // 3. Insert new privates and update changed plan-owned fields on active privates.
    // Reconciled privates and retired squads are never overwritten or reactivated.
    for unit in &proposed.units {
        for helper in &unit.privates {
            if existing_units
                .get(&helper.squad)
                .is_some_and(|squad| squad.retired_at.is_some())
            {
                continue;
            }
            match existing_privates.get(&helper.id) {
                None => {
                    group.insert_unit_private(&NewGroupUnitPrivate {
                        private_id: &helper.id,
                        squad_id: &helper.squad,
                        platoon_id: &helper.platoon,
                        reports_to: &helper.reports_to,
                        provider: &helper.provider,
                        model: helper.model.as_deref(),
                        effort: helper.effort.as_deref(),
                        created_at: at,
                    })?;
                }
                Some(existing) if existing.status != PrivateStatus::Active => continue,
                Some(existing) => {
                    let changed = existing.squad_id != helper.squad
                        || existing.platoon_id != helper.platoon
                        || existing.reports_to != helper.reports_to
                        || existing.provider != helper.provider
                        || existing.model.as_deref() != helper.model.as_deref()
                        || existing.effort.as_deref() != helper.effort.as_deref();
                    if changed {
                        let _ = group.update_unit_private(&UpdateGroupUnitPrivate {
                            private_id: &helper.id,
                            squad_id: &helper.squad,
                            platoon_id: &helper.platoon,
                            reports_to: &helper.reports_to,
                            provider: &helper.provider,
                            model: helper.model.as_deref(),
                            effort: helper.effort.as_deref(),
                        })?;
                    }
                }
            }
        }
    }

    // 4. Delete removed active unjoined units (squads before enclosing units).
    // Retired units, units with remaining child rows, occupied seats, and squads still referenced
    // by reconciled privates are preserved by the guarded store delete.
    let mut to_remove: Vec<&GroupUnitRecord> = removing_unit_ids
        .iter()
        .copied()
        .filter_map(|id| existing_units.get(id))
        .collect();
    to_remove.sort_unstable_by_key(|unit| {
        let leaf_rank = match unit.kind {
            UnitKind::Squad => 0u8,
            UnitKind::Platoon => 1,
            UnitKind::Company => 2,
            UnitKind::Battalion => 3,
            UnitKind::ArmyGroup => 4,
        };
        (leaf_rank, unit.unit_id.as_str())
    });
    for unit in to_remove {
        if !group.delete_planned_unit(&unit.unit_id)?
            && let Some(seat) = unit.commander_seat.as_deref()
            && let Some(&target_unit) = proposed_active_commanders.get(seat)
        {
            return Err(retained_commander_error(&unit.unit_id, seat, target_unit).into());
        }
    }
    for (unit_id, unit) in &existing_units {
        if unit.retired_at.is_some()
            || prop_unit_ids.contains(unit_id.as_str())
            || removing_unit_ids.contains(unit_id.as_str())
        {
            continue;
        }
        if let Some(seat) = unit.commander_seat.as_deref()
            && let Some(&target_unit) = proposed_active_commanders.get(seat)
        {
            return Err(retained_commander_error(unit_id, seat, target_unit).into());
        }
    }

    Ok(())
}

pub(super) fn repo_map(expanded: &ExpandedPlan) -> BTreeMap<&str, &str> {
    expanded
        .units
        .iter()
        .filter_map(|unit| Some((unit.id.as_str(), unit.repo.as_deref()?)))
        .collect()
}

pub(super) fn resolved_unit_repo<'a>(
    unit: &'a ExpandedUnit,
    repo_by_unit: &BTreeMap<&str, &'a str>,
) -> Option<&'a str> {
    unit.repo.as_deref().or_else(|| {
        unit.parent
            .as_deref()
            .and_then(|parent| repo_by_unit.get(parent).copied())
    })
}
