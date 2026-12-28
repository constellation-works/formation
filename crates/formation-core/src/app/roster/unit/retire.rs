use super::pickup::{is_empty_helper_pickup, validate_pickup_evidence, validate_pickup_text};
use super::{
    ArtifactId, ArtifactStatus, AuditInput, BTreeSet, Ctx, Error, Failure, GENERAL,
    GroupChangeKind, GroupTx, GroupUnitRecord, GroupUpdate, HOME_GROUP, HashSet, Instant,
    PlatoonMode, PrivateStatus, RetireGroupUnit, RetireUnitRequest, RosterSeat, STRUCTURAL_RULE,
    UNIT_ID_RESERVED, UnitKind, UnitPickupRecord, UnitRetirement, authorize_structural, catalog,
    check_not_closed, check_unit_kind, commit_plan_tx, composition, find_unit,
    guard_start_in_flight, mode, occupied_obligations, plan, retired_set_tx, rfc3339, runtime,
    seed_units_from_plan_tx, snapshot_units, validate_optional_text, validate_unit_id,
};

/// Permanently retire an active platoon or squad after confirming pickup and non-abandonment.
pub(crate) fn retire(ctx: &Ctx<'_>, request: RetireUnitRequest) -> Result<UnitRetirement, Error> {
    validate_unit_id(&request.id, UNIT_ID_RESERVED)?;
    validate_optional_text(request.reason.as_deref(), "reason")?;

    let (store, group_id) = composition::resolve_home_group(ctx.env, HOME_GROUP)?;
    let session = composition::known_session(ctx.env)?;
    let now = (ctx.clock)();
    let at = now.unix_timestamp();
    let start = Instant::now();

    if !request.confirm {
        let snapshot = store.read_compat()?;
        let group = snapshot.group(&group_id)?;
        let record = group.record();
        check_not_closed(record)?;
        let roster = group.roster().seats()?;
        let _ = authorize_structural(
            session.as_ref(),
            |sess| snapshot.session_route(sess),
            &group_id,
            &roster,
            STRUCTURAL_RULE,
        )?;
        let units = snapshot_units(&group)?;
        let target = find_unit(&units, &request.id, group_id.as_str())?;
        check_unit_kind(target, request.kind)?;
        if target.retired_at.is_some() {
            return Err(Failure::Refused(
                "unit_retired",
                format!(
                    "unit `{}` is already retired in group `{group_id}`",
                    target.unit_id
                ),
            )
            .into());
        }
        return Err(Failure::Refused(
            "confirmation_required",
            format!(
                "retiring {} `{}` in group `{group_id}` is permanent and reserves its ID against \
                 reuse; pass --confirm with pickup details to retire",
                request.kind.as_str(),
                target.unit_id
            ),
        )
        .into());
    }

    let claims = validate_pickup_text(request.claims.as_deref(), "claims", false)?;
    let worktree = validate_pickup_text(request.worktree.as_deref(), "worktree", false)?;
    let helper_results =
        validate_pickup_text(request.helper_results.as_deref(), "helper-results", false)?;
    let evidence = validate_pickup_evidence(&request.evidence)?;

    store.write(|tx| {
        let record = tx
            .groups()
            .get(&group_id)?
            .ok_or_else(|| Failure::GroupNotFound(group_id.to_string()))?;
        check_not_closed(&record)?;
        let group = tx.group(&group_id)?;
        let roster = group.roster().seats()?;
        let actor = authorize_structural(
            session.as_ref(),
            |sess| tx.session_route(sess),
            &group_id,
            &roster,
            STRUCTURAL_RULE,
        )?;
        seed_units_from_plan_tx(&group, at)?;
        let units = group.units()?;
        let target = find_unit(&units, &request.id, group_id.as_str())?.clone();
        check_unit_kind(&target, request.kind)?;
        if target.retired_at.is_some() {
            return Err(Failure::Refused(
                "unit_retired",
                format!(
                    "unit `{}` is already retired in group `{group_id}`",
                    target.unit_id
                ),
            )
            .into());
        }

        mode::guard_pending(
            &group,
            target
                .parent_id
                .as_deref()
                .filter(|_| target.kind == UnitKind::Squad)
                .unwrap_or(&target.unit_id),
        )?;
        verify_artifact_evidence(&group, &evidence)?;

        let (retiring_units, default_owner) = plan_retirement(&units, &target, group_id.as_str())?;
        let retiring_seat_names: Vec<String> = retiring_units
            .iter()
            .filter_map(|unit| unit.commander_seat.clone())
            .collect();
        let retiring_seat_set: HashSet<&str> =
            retiring_seat_names.iter().map(String::as_str).collect();
        let retired_seats_before = retired_set_tx(&group)?;

        let pickup_owner = resolve_pickup_owner(
            request.pickup_by.as_deref(),
            default_owner.as_deref(),
            &roster,
            &retired_seats_before,
            &retiring_seat_set,
        )?;

        let mut active_privates = Vec::new();
        for unit in &retiring_units {
            for helper in group.unit_privates(Some(&unit.unit_id))? {
                if helper.status == PrivateStatus::Active {
                    active_privates.push(helper.private_id);
                }
            }
        }
        if !active_privates.is_empty() && is_empty_helper_pickup(&helper_results) {
            return Err(Failure::Refused(
                "retirement_abandonment",
                format!(
                    "cannot retire {} `{}` without picking up active private helper results ({}); \
                     pass verified --helper-results describing what was collected",
                    request.kind.as_str(),
                    target.unit_id,
                    active_privates.join(", ")
                ),
            )
            .into());
        }

        for seat_name in &retiring_seat_names {
            guard_start_in_flight(&store, &group, seat_name)?;
            let obligations = occupied_obligations(
                &group,
                &roster,
                seat_name,
                &retiring_seat_set,
                &retired_seats_before,
                at,
            )?;
            if !obligations.is_empty() {
                return Err(Failure::Refused(
                    "seat_obligations",
                    format!(
                        "cannot retire {} `{}` while obligations remain on seat `{seat_name}`: {}",
                        request.kind.as_str(),
                        target.unit_id,
                        obligations.join("; ")
                    ),
                )
                .into());
            }
        }

        let mut affected: Vec<String> = retiring_units
            .iter()
            .map(|unit| unit.unit_id.clone())
            .chain(retiring_seat_names.iter().cloned())
            .collect();
        affected.sort_unstable();
        affected.dedup();
        let reason_text = request.reason.as_deref().unwrap_or("unit retire");
        let updated = tx.groups().update(
            &group_id,
            &GroupUpdate {
                expected_revision: record.revision,
                kind: GroupChangeKind::Update,
                title: None,
                actor: Some(&actor),
                reason: reason_text,
                at,
                affected_ids: &affected,
                evidence_refs: &evidence,
            },
        )?;

        let group = tx.group(&group_id)?;
        let mut reconciled_privates = Vec::new();
        let mut sessions_released = 0usize;
        let mut retired_unit_ids = Vec::with_capacity(retiring_units.len());
        let mut retired_seat_ids = Vec::with_capacity(retiring_seat_names.len());

        for unit in &retiring_units {
            let reconciled = group.retire_unit(&RetireGroupUnit {
                unit_id: &unit.unit_id,
                retired_at: at,
                retired_by: &actor,
                retire_reason: request.reason.as_deref(),
                pickup_claims: &claims,
                pickup_evidence: &evidence,
                pickup_worktree: &worktree,
                pickup_helper_results: &helper_results,
                pickup_owner: &pickup_owner,
            })?;
            reconciled_privates.extend(reconciled);
            retired_unit_ids.push(unit.unit_id.clone());

            if let Some(seat_name) = unit.commander_seat.as_deref() {
                let state = group.seats().get(seat_name)?;
                match state {
                    Some(existing) if existing.retired_at.is_some() => {}
                    Some(existing) => {
                        if existing.session_id.is_some() {
                            sessions_released += 1;
                        }
                        let _ = group.seats().retire(seat_name, existing.generation, at)?;
                    }
                    None => {
                        let _ = group.seats().retire_planned(seat_name, at)?;
                    }
                }
                group.drop_planned_starts(&[seat_name.to_owned()])?;
                group.invalidate_start_assignments(&[seat_name.to_owned()])?;
                retired_seat_ids.push(seat_name.to_owned());
            }
        }

        remove_units_from_plan_tx(&group, &retired_unit_ids, updated.revision)?;

        runtime::record_group_transaction(
            ctx,
            &group,
            runtime::AuditAction::new(
                "unit retire",
                [
                    ("kind", AuditInput::Redacted),
                    ("confirm", AuditInput::Flag(true)),
                ],
            ),
            runtime::AuditCaller {
                seat: &actor,
                terminal: session.is_none(),
            },
            &target.unit_id,
            now,
            start,
        )?;

        Ok(UnitRetirement {
            group: group_id.to_string(),
            revision: updated.revision,
            unit: target.unit_id,
            kind: target.kind.as_str().to_owned(),
            parent: target.parent_id.unwrap_or_default(),
            retired_units: retired_unit_ids,
            retired_seats: retired_seat_ids,
            reconciled_privates,
            retired_at: rfc3339(at).unwrap_or_default(),
            retired_by: actor,
            reason: request.reason,
            pickup: UnitPickupRecord {
                owner: pickup_owner,
                claims,
                evidence,
                worktree,
                helper_results,
            },
            sessions_released,
            artifacts_preserved: true,
            history_preserved: true,
            grants_authority: false,
            grants_routes: false,
        })
    })
}

fn plan_retirement(
    units: &[GroupUnitRecord],
    target: &GroupUnitRecord,
    group_id: &str,
) -> Result<(Vec<GroupUnitRecord>, Option<String>), Error> {
    match target.kind {
        UnitKind::Squad => {
            let parent_id = target.parent_id.as_deref().ok_or_else(|| {
                Failure::Refused(
                    "invalid_parent",
                    format!("squad `{}` has no parent platoon", target.unit_id),
                )
            })?;
            let platoon = units
                .iter()
                .find(|unit| unit.unit_id == parent_id)
                .ok_or_else(|| {
                    Failure::Refused(
                        "unknown_parent",
                        format!("parent platoon `{parent_id}` not found in group `{group_id}`"),
                    )
                })?;
            if platoon.mode == Some(PlatoonMode::Attack) && platoon.retired_at.is_none() {
                let active_squads = units
                    .iter()
                    .filter(|unit| {
                        unit.kind == UnitKind::Squad
                            && unit.parent_id.as_deref() == Some(parent_id)
                            && unit.retired_at.is_none()
                    })
                    .count();
                if active_squads <= 1 {
                    return Err(Failure::Refused(
                        "last_attack_squad",
                        format!(
                            "cannot retire the last required squad `{}` of attack platoon \
                             `{parent_id}`; retire the platoon or switch it to defend mode first",
                            target.unit_id
                        ),
                    )
                    .into());
                }
            }
            Ok((vec![target.clone()], platoon.commander_seat.clone()))
        }
        UnitKind::Platoon => {
            let parent_id = target.parent_id.as_deref().ok_or_else(|| {
                Failure::Refused(
                    "invalid_parent",
                    format!("platoon `{}` has no parent unit", target.unit_id),
                )
            })?;
            let parent = units
                .iter()
                .find(|unit| unit.unit_id == parent_id)
                .ok_or_else(|| {
                    Failure::Refused(
                        "unknown_parent",
                        format!("parent unit `{parent_id}` not found in group `{group_id}`"),
                    )
                })?;
            if parent.kind == UnitKind::Company && parent.retired_at.is_none() {
                let remaining = units
                    .iter()
                    .filter(|unit| {
                        unit.kind == UnitKind::Platoon
                            && unit.parent_id.as_deref() == Some(parent_id)
                            && unit.retired_at.is_none()
                            && unit.unit_id != target.unit_id
                    })
                    .count();
                if remaining < catalog::COMPANY_MIN_PLATOONS {
                    return Err(Failure::Refused(
                        "company_platoon_limit",
                        format!(
                            "cannot retire the last platoon `{}` in active company `{parent_id}`",
                            target.unit_id
                        ),
                    )
                    .into());
                }
            }
            let active_squads: Vec<GroupUnitRecord> = units
                .iter()
                .filter(|unit| {
                    unit.kind == UnitKind::Squad
                        && unit.parent_id.as_deref() == Some(target.unit_id.as_str())
                        && unit.retired_at.is_none()
                })
                .cloned()
                .collect();
            let mut order = Vec::new();
            match (target.mode, active_squads.len()) {
                (_, 0) => {}
                (Some(PlatoonMode::Attack), 1) => {
                    order.push(active_squads[0].clone());
                }
                _ => {
                    let names: Vec<&str> = active_squads
                        .iter()
                        .map(|unit| unit.unit_id.as_str())
                        .collect();
                    return Err(Failure::Refused(
                        "active_child_units",
                        format!(
                            "retire active squad(s) ({}) before retiring platoon `{}`",
                            names.join(", "),
                            target.unit_id
                        ),
                    )
                    .into());
                }
            }
            order.push(target.clone());
            Ok((order, parent.commander_seat.clone()))
        }
        other @ (UnitKind::ArmyGroup | UnitKind::Battalion | UnitKind::Company) => {
            Err(Failure::Usage(
                "unsupported_unit_kind",
                format!("unit retire does not support kind `{}`", other.as_str()),
            )
            .into())
        }
    }
}

fn resolve_pickup_owner(
    requested: Option<&str>,
    default_owner: Option<&str>,
    roster: &[RosterSeat],
    retired_seats: &BTreeSet<String>,
    retiring_seats: &HashSet<&str>,
) -> Result<String, Error> {
    let owner = requested
        .or(default_owner)
        .ok_or_else(|| {
            Failure::Refused(
                "invalid_pickup_owner",
                "no active superior seat is available for pickup; pass `--pickup-by <seat>`"
                    .to_owned(),
            )
        })?
        .trim();
    if owner.is_empty() {
        return Err(Failure::Usage(
            "invalid_pickup_owner",
            "`--pickup-by` must name an active accepting seat".to_owned(),
        )
        .into());
    }
    if owner == GENERAL {
        return Ok(GENERAL.to_owned());
    }
    if retiring_seats.contains(owner) {
        return Err(Failure::Refused(
            "invalid_pickup_owner",
            format!("retiring seat `{owner}` cannot accept its own handoff pickup"),
        )
        .into());
    }
    if !roster.iter().any(|seat| seat.name == owner) || retired_seats.contains(owner) {
        return Err(Failure::Refused(
            "invalid_pickup_owner",
            format!("pickup owner `{owner}` must be an active seat on this group's roster"),
        )
        .into());
    }
    Ok(owner.to_owned())
}

fn verify_artifact_evidence(group: &GroupTx<'_>, evidence: &[String]) -> Result<(), Error> {
    for item in evidence {
        if item.starts_with("art-") {
            let id = ArtifactId::try_new(item.as_str()).map_err(|error| {
                Failure::Usage("invalid_artifact_id", format!("{item:?}: {error}"))
            })?;
            let record = group.artifacts().get(&id)?.ok_or_else(|| {
                Failure::Refused(
                    "artifact_not_found",
                    format!(
                        "evidence artifact `{item}` does not exist in group `{}`",
                        group.group_id()
                    ),
                )
            })?;
            if record.status != ArtifactStatus::Ready {
                return Err(Failure::Refused(
                    "artifact_not_ready",
                    format!(
                        "evidence artifact `{item}` is `{}` and not ready for pickup",
                        record.status.as_str()
                    ),
                )
                .into());
            }
        }
    }
    Ok(())
}

fn remove_units_from_plan_tx(
    group: &GroupTx<'_>,
    retired_ids: &[String],
    revision: u64,
) -> Result<(), Error> {
    let Some(stored) = group.plan()? else {
        return Ok(());
    };
    let mut plan = plan::decode_plan(stored.plan.as_bytes()).map_err(|error| {
        Failure::Refused(
            "group_corrupt",
            format!("stored group plan is unreadable: {error}"),
        )
    })?;
    let removed: HashSet<&str> = retired_ids.iter().map(String::as_str).collect();
    plan.units
        .retain(|unit| !removed.contains(unit.id.as_str()));
    commit_plan_tx(group, &plan, revision)
}
