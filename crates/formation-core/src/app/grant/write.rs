//! Grant and withhold changes, and the mail and wakes that follow them.

use cw_base::Error;
use formation_store::contract::{
    GrantOrigin as Origin, GrantRecord, GrantTargetKind, NewGrant, RevokeStatus, rfc3339,
};
use formation_store::{GroupId, GroupTx, HomeStore};
use std::collections::HashSet;

use super::guard::{
    Authority, GrantRoster, own_authority, require_group_authority_tx,
    require_joined_caller_group_tx, require_roster_group_tx, retired_target,
};
use super::{ClassSpec, EffectiveSeat, GrantEffect, GrantView, Outcome, catalog, rule};
use crate::app::roster::catalog::GroupVersion;
use crate::composition::Caller;
use crate::runtime;
use crate::runtime::Ctx;

pub(super) struct MutationInput<'a> {
    pub(super) effect: GrantEffect,
    pub(super) to: &'a str,
    pub(super) class: &'a str,
    pub(super) workspace: &'a str,
    pub(super) limit: Option<&'a str>,
    pub(super) lifetime: &'a str,
    pub(super) source: Option<&'a str>,
}

/// Who sends grant-change notification envelopes.
pub(super) struct Notifier<'a> {
    pub(super) seat: &'a str,
    pub(super) terminal: bool,
}

/// The seats a change can reach and the classes in force after it.
pub(super) struct Audience<'a> {
    pub(super) roster: &'a GrantRoster<'a>,
    pub(super) joined: &'a HashSet<String>,
    pub(super) classes: &'a [ClassSpec<'a>],
}

/// What changed, for the mail each affected seat receives.
pub(super) enum Change<'a> {
    /// One room grant or withhold was added or revoked.
    Grant {
        grant: &'a GrantRecord,
        action: &'a str,
        self_entered: bool,
    },
    /// The house grants file was loaded.
    Load { entries: usize, classes: usize },
}

pub(super) fn record_grant_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    now_sec: i64,
    now_ns: i64,
    input: &MutationInput<'_>,
) -> Result<(Outcome, Vec<String>), Error> {
    home.write_group(group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let roster = require_roster_group_tx(tx)?;
        let entered_by = require_joined_caller_group_tx(tx, caller, &roster)?;
        let command = match input.effect {
            GrantEffect::Grant => "grant add",
            GrantEffect::Withhold => "grant withhold",
        };
        require_group_authority_tx(tx, caller, &entered_by, command)?;
        let terminal = matches!(caller, Caller::Admiral);

        let house = tx.grants().house_classes()?;
        let classes = catalog::with_house(&house);
        rule::validate_class_for_mutation_for(version, input.class, &classes)?;
        let workspace = rule::validate_write_workspace(input.workspace, &roster)?;
        let lifetime = rule::validate_lifetime(input.lifetime)?;
        let source = rule::resolve_source_for(version, input.source, terminal)?;
        let limit = rule::validate_limit(input.limit)?;
        let (target_kind, target) = rule::resolve_holder_for(version, input.to, &roster)?;
        let roster = GrantRoster::group(&roster, &tx.snapshot()?)?;
        if target_kind == GrantTargetKind::Seat && roster.is_retired(&target) {
            return Err(retired_target(&target, group));
        }

        let joined: HashSet<String> = tx.seats().all_active_names()?.into_iter().collect();
        let before_grants = tx.grants().active()?;
        let before_map =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &classes);

        let inserted = tx.grants().insert(&NewGrant {
            effect: input.effect,
            target_kind,
            target: &target,
            class: input.class,
            workspace,
            limit,
            lifetime,
            origin: Origin::Room,
            source,
            entered_by: Some(entered_by.as_str()),
            entered_at: now_sec,
            entered_at_ns: now_ns,
        })?;

        let after_grants = tx.grants().active()?;
        Authority::new(&before_grants, &classes).require_no_gain(
            &Authority::new(&after_grants, &classes),
            version,
            &roster,
            &entered_by,
            caller,
        )?;
        let self_entered = rule::is_self_entered(&inserted, roster.seats);
        // A grant for the writer must not remain dormant behind a stronger withhold.
        if self_entered {
            return Err(own_authority(input.class, workspace));
        }
        let action = match input.effect {
            GrantEffect::Grant => "added",
            GrantEffect::Withhold => "withheld",
        };
        let notified = notify_changed_group(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &classes,
            },
            &before_map,
            &after_grants,
            &Change::Grant {
                grant: &inserted,
                action,
                self_entered,
            },
            Notifier {
                seat: entered_by.as_str(),
                terminal,
            },
            now_sec,
        )?;

        Ok((
            Outcome::Recorded {
                grant: grant_view(inserted, self_entered),
                notified: notified.clone(),
            },
            notified,
        ))
    })
}

pub(super) fn revoke_grant_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    now_sec: i64,
    id: i64,
) -> Result<(Outcome, Vec<String>), Error> {
    home.write_group(group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let roster = require_roster_group_tx(tx)?;
        let revoked_by = require_joined_caller_group_tx(tx, caller, &roster)?;
        require_group_authority_tx(tx, caller, &revoked_by, "grant revoke")?;
        let terminal = matches!(caller, Caller::Admiral);

        let house = tx.grants().house_classes()?;
        let classes = catalog::with_house(&house);
        let roster = GrantRoster::group(&roster, &tx.snapshot()?)?;
        let joined: HashSet<String> = tx.seats().all_active_names()?.into_iter().collect();
        let before_grants = tx.grants().active()?;
        if before_grants
            .iter()
            .any(|grant| grant.id == id && grant.origin == Origin::HouseFile)
        {
            return Err(rule::refused(
                "grant_standing",
                format!(
                    "grant `{id}` is a house-file entry; change the grants file and load it again"
                ),
            ));
        }
        let before_map =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &classes);

        let revoked = match tx.grants().revoke(id, Some(revoked_by.as_str()), now_sec)? {
            RevokeStatus::Revoked(record) => *record,
            RevokeStatus::NotFound => {
                return Err(rule::refused(
                    "unknown_grant",
                    format!("no grant `{id}` in this group; run `formation grant list` to see ids"),
                ));
            }
            RevokeStatus::AlreadyRevoked => {
                return Err(rule::refused(
                    "grant_already_revoked",
                    format!("grant `{id}` is already revoked"),
                ));
            }
        };

        let after_grants = tx.grants().active()?;
        Authority::new(&before_grants, &classes).require_no_gain(
            &Authority::new(&after_grants, &classes),
            version,
            &roster,
            &revoked_by,
            caller,
        )?;
        let self_entered = rule::is_self_entered(&revoked, roster.seats);
        let notified = notify_changed_group(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &classes,
            },
            &before_map,
            &after_grants,
            &Change::Grant {
                grant: &revoked,
                action: "revoked",
                self_entered,
            },
            Notifier {
                seat: revoked_by.as_str(),
                terminal,
            },
            now_sec,
        )?;

        Ok((
            Outcome::Revoked {
                id,
                revoked_by: Some(revoked_by),
                revoked_at: rfc3339(now_sec),
                notified: notified.clone(),
            },
            notified,
        ))
    })
}

pub(super) fn snapshot_effective_for(
    version: GroupVersion,
    roster: &GrantRoster<'_>,
    joined: &HashSet<String>,
    grants: &[GrantRecord],
    classes: &[ClassSpec<'_>],
) -> Vec<(String, EffectiveSeat)> {
    roster
        .current_seats()
        .filter(|seat| joined.contains(&seat.name))
        .map(|seat| {
            (
                seat.name.clone(),
                rule::effective_for_seat_for(version, seat, roster, grants, classes),
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn notify_changed_group(
    tx: &GroupTx<'_>,
    version: GroupVersion,
    audience: &Audience<'_>,
    before: &[(String, EffectiveSeat)],
    after_grants: &[GrantRecord],
    change: &Change<'_>,
    notifier: Notifier<'_>,
    now_sec: i64,
) -> Result<Vec<String>, Error> {
    let sender = notifier.seat;
    let mut next_seq = tx.messages().next_receipt()?;
    let mut notified = Vec::new();

    for (seat_name, before_effective) in before {
        if !audience.joined.contains(seat_name) {
            continue;
        }
        let Some(roster_seat) = audience
            .roster
            .current_seats()
            .find(|seat| seat.name == *seat_name)
        else {
            continue;
        };
        let after_effective = rule::effective_for_seat_for(
            version,
            roster_seat,
            audience.roster,
            after_grants,
            audience.classes,
        );
        if *before_effective == after_effective {
            continue;
        }

        let (body, label) = match change {
            Change::Grant {
                grant,
                action,
                self_entered,
            } => (
                rule::format_change_mail(seat_name, action, grant, *self_entered, &after_effective),
                format!("grant-{}-{action}", grant.id),
            ),
            Change::Load { entries, classes } => (
                rule::format_load_mail(seat_name, *entries, *classes, &after_effective),
                "grants-load".to_owned(),
            ),
        };
        let message_id = runtime::reserve_envelope_id(tx, sender, &mut next_seq, &label)?;

        let receipt = tx
            .messages()
            .insert(sender, seat_name, &message_id, &body, now_sec)?;
        if notifier.terminal {
            tx.messages().mark_terminal(receipt)?;
        }
        notified.push(seat_name.clone());
    }

    Ok(notified)
}

pub(super) fn wake_notified(ctx: &Ctx<'_>, notified: &[String], queue: &dyn Fn(&str) -> bool) {
    for seat in notified {
        crate::app::wake::after_commit(ctx, seat, queue);
    }
}

pub(super) fn grant_view(record: GrantRecord, self_entered: bool) -> GrantView {
    GrantView {
        id: record.id,
        effect: record.effect,
        to: record.target,
        target_kind: record.target_kind,
        class: record.class,
        workspace: record.workspace,
        limit: record.limit,
        lifetime: record.lifetime,
        source: record.source,
        entered_by: record.entered_by,
        entered_at: rfc3339(record.entered_at),
        self_entered,
        origin: record.origin,
    }
}
