//! `house load`: replace the room's house catalog together.

use cw_base::{Error, Kind};
use formation_store::contract::{
    GrantLifetime, GrantOrigin, GrantRecord, NewGrant, NewRule, RuleLifetime, RuleOrigin,
    RuleRecord,
};
use formation_store::{GroupId, HomeStore, Store};
use std::collections::HashSet;

use super::binding::{self, RuleListWarning};
use super::house::{self, Entry, RuleEntry};
use super::{
    Audience, Change, Notifier, Outcome, catalog, notify_changed, notify_changed_group,
    require_group_authority_tx, require_joined_caller_group_tx, require_joined_caller_tx,
    require_room_authority_tx, require_roster_group_tx, require_roster_tx, snapshot_effective_for,
};
use crate::app::roster::catalog::GroupVersion;
use crate::composition::Caller;

/// What a `house load` changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// The catalog version that was read (1, 2 or 3).
    pub version: u32,
    /// Classes the catalog adds to the authority catalog.
    pub classes: usize,
    /// Subjects the catalog declares.
    pub subjects: usize,
    /// Standing withholds the catalog holds.
    pub grants: usize,
    /// Standing rules the catalog holds.
    pub rules: usize,
    /// Earlier house grant entries this load replaced.
    pub replaced: usize,
    /// Earlier house rules this load replaced.
    pub rules_replaced: usize,
    /// Whether the catalog matched what the room already held, so nothing changed.
    pub unchanged: bool,
    /// Joined seats mailed because their effective authority list changed.
    pub notified: Vec<String>,
    /// Workspaces named by loaded rules that no seat in the roster is staffed for.
    pub unstaffed_workspaces: Vec<String>,
    /// Warnings for seats whose rule list passes 32 rules or 8 KB.
    pub warnings: Vec<RuleListWarning>,
}

type GrantKey<'a> = (
    &'static str,
    &'static str,
    &'a str,
    &'a str,
    &'a str,
    Option<&'a str>,
    &'a str,
);

type RuleKey<'a> = (
    &'a str,
    &'a str,
    &'a [String],
    &'a [String],
    &'a [String],
    &'a str,
    &'a [String],
    &'a [String],
    &'a [String],
    Option<&'a str>,
);

pub(super) fn load(
    store: &Store,
    caller: &Caller,
    now_sec: i64,
    now_ns: i64,
    bytes: &[u8],
    action: &str,
) -> Result<(Outcome, Vec<String>), Error> {
    let decoded = house::decode(bytes)?;
    store.write(|tx| {
        if tx.closure()?.is_some() {
            return Err(Error::new(
                Kind::Refused,
                "room_closed",
                std::io::Error::other("room is closed; its house catalog is pinned"),
            ));
        }
        let version = GroupVersion::from_record(tx.group().get()?.as_ref());
        let roster = require_roster_tx(tx)?;
        let loaded_by = require_joined_caller_tx(tx, caller, &roster)?;
        require_room_authority_tx(tx, caller, &loaded_by, action)?;
        let file = decoded.validate_for(version, &roster)?;

        let before_house = tx.grants().house_classes()?;
        let before_grants = tx.grants().active()?;
        let before_subjects = tx.rules().subjects()?;
        let before_rules = tx.rules().active()?;
        let (grants_unchanged, held_grants) = unchanged_grants(&file.entries, &before_grants);
        let (rules_unchanged, held_rules) = unchanged_rules(&file.rules, &before_rules);
        let unstaffed = binding::unstaffed_workspaces(&roster, &file.rules);
        let mut loaded = Loaded {
            version: file.version,
            classes: file.classes.len(),
            subjects: file.subjects.len(),
            grants: file.entries.len(),
            rules: file.rules.len(),
            replaced: if grants_unchanged { 0 } else { held_grants },
            rules_replaced: if rules_unchanged { 0 } else { held_rules },
            unchanged: false,
            notified: Vec::new(),
            unstaffed_workspaces: unstaffed,
            warnings: Vec::new(),
        };
        if grants_unchanged
            && rules_unchanged
            && file.classes == before_house
            && file.subjects == before_subjects
        {
            loaded.unchanged = true;
            loaded.warnings = binding::seat_size_warnings_for(version, &roster, &before_rules);
            return Ok((Outcome::Loaded(loaded), Vec::new()));
        }

        let joined: HashSet<String> = tx.seats().all_names()?.into_iter().collect();
        let before_classes = catalog::with_house(&before_house);
        let before =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &before_classes);

        if !grants_unchanged {
            tx.grants()
                .revoke_house(Some(loaded_by.as_str()), now_sec)?;
            for entry in &file.entries {
                tx.grants().insert(&NewGrant {
                    effect: entry.effect,
                    target_kind: entry.target_kind,
                    target: &entry.target,
                    class: &entry.class,
                    workspace: &entry.workspace,
                    limit: entry.limit.as_deref(),
                    lifetime: GrantLifetime::Standing,
                    origin: GrantOrigin::HouseFile,
                    source: &entry.source,
                    entered_by: Some(loaded_by.as_str()),
                    entered_at: now_sec,
                    entered_at_ns: now_ns,
                })?;
            }
        }
        if file.classes != before_house {
            tx.grants().replace_house_classes(&file.classes)?;
        }
        if file.subjects != before_subjects {
            tx.rules().replace_subjects(&file.subjects)?;
        }
        if !rules_unchanged {
            let new_rules: Vec<NewRule<'_>> = file
                .rules
                .iter()
                .map(|entry| NewRule {
                    id: &entry.id,
                    rule: &entry.rule,
                    to: &entry.to,
                    workspaces: &entry.workspaces,
                    about: &entry.about,
                    source: &entry.source,
                    supersedes: &entry.supersedes,
                    instead_of: &entry.instead_of,
                    beside: &entry.beside,
                    enforced_by: entry.enforced_by.as_deref(),
                    lifetime: RuleLifetime::Standing,
                    origin: RuleOrigin::House,
                    entered_by: Some(loaded_by.as_str()),
                    entered_at: now_sec,
                    entered_at_ns: now_ns,
                })
                .collect();
            tx.rules()
                .replace_house_rules(&new_rules, Some(loaded_by.as_str()), now_sec)?;
        }
        let after_grants = tx.grants().active()?;
        let after_rules = tx.rules().active()?;
        loaded.warnings = binding::seat_size_warnings_for(version, &roster, &after_rules);

        let after_classes = catalog::with_house(&file.classes);
        let notified = notify_changed(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &after_classes,
            },
            &before,
            &after_grants,
            &Change::Load {
                entries: loaded.grants,
                classes: loaded.classes,
            },
            Notifier {
                seat: loaded_by.as_str(),
                terminal: matches!(caller, Caller::Admiral),
            },
            now_sec,
        )?;
        loaded.notified.clone_from(&notified);
        Ok((Outcome::Loaded(loaded), notified))
    })
}

pub(super) fn load_group(
    home: &HomeStore,
    group: &GroupId,
    caller: &Caller,
    now_sec: i64,
    now_ns: i64,
    bytes: &[u8],
    action: &str,
) -> Result<(Outcome, Vec<String>), Error> {
    let decoded = house::decode(bytes)?;
    home.write_group(group, |tx| {
        let version = GroupVersion::from_format(tx.record().format_version);
        let roster = require_roster_group_tx(tx)?;
        let loaded_by = require_joined_caller_group_tx(tx, caller, &roster)?;
        require_group_authority_tx(tx, caller, &loaded_by, action)?;
        let file = decoded.validate_for(version, &roster)?;

        let before_house = tx.grants().house_classes()?;
        let before_grants = tx.grants().active()?;
        let before_subjects = tx.rules().subjects()?;
        let before_rules = tx.rules().active()?;
        let (grants_unchanged, held_grants) = unchanged_grants(&file.entries, &before_grants);
        let (rules_unchanged, held_rules) = unchanged_rules(&file.rules, &before_rules);
        let unstaffed = binding::unstaffed_workspaces(&roster, &file.rules);
        let mut loaded = Loaded {
            version: file.version,
            classes: file.classes.len(),
            subjects: file.subjects.len(),
            grants: file.entries.len(),
            rules: file.rules.len(),
            replaced: if grants_unchanged { 0 } else { held_grants },
            rules_replaced: if rules_unchanged { 0 } else { held_rules },
            unchanged: false,
            notified: Vec::new(),
            unstaffed_workspaces: unstaffed,
            warnings: Vec::new(),
        };
        if grants_unchanged
            && rules_unchanged
            && file.classes == before_house
            && file.subjects == before_subjects
        {
            loaded.unchanged = true;
            loaded.warnings = binding::seat_size_warnings_for(version, &roster, &before_rules);
            return Ok((Outcome::Loaded(loaded), Vec::new()));
        }

        let joined: HashSet<String> = tx.seats().all_active_names()?.into_iter().collect();
        let before_classes = catalog::with_house(&before_house);
        let before =
            snapshot_effective_for(version, &roster, &joined, &before_grants, &before_classes);

        if !grants_unchanged {
            tx.grants()
                .revoke_house(Some(loaded_by.as_str()), now_sec)?;
            for entry in &file.entries {
                tx.grants().insert(&NewGrant {
                    effect: entry.effect,
                    target_kind: entry.target_kind,
                    target: &entry.target,
                    class: &entry.class,
                    workspace: &entry.workspace,
                    limit: entry.limit.as_deref(),
                    lifetime: GrantLifetime::Standing,
                    origin: GrantOrigin::HouseFile,
                    source: &entry.source,
                    entered_by: Some(loaded_by.as_str()),
                    entered_at: now_sec,
                    entered_at_ns: now_ns,
                })?;
            }
        }
        if file.classes != before_house {
            tx.grants().replace_house_classes(&file.classes)?;
        }
        if file.subjects != before_subjects {
            tx.rules().replace_subjects(&file.subjects)?;
        }
        if !rules_unchanged {
            let new_rules: Vec<NewRule<'_>> = file
                .rules
                .iter()
                .map(|entry| NewRule {
                    id: &entry.id,
                    rule: &entry.rule,
                    to: &entry.to,
                    workspaces: &entry.workspaces,
                    about: &entry.about,
                    source: &entry.source,
                    supersedes: &entry.supersedes,
                    instead_of: &entry.instead_of,
                    beside: &entry.beside,
                    enforced_by: entry.enforced_by.as_deref(),
                    lifetime: RuleLifetime::Standing,
                    origin: RuleOrigin::House,
                    entered_by: Some(loaded_by.as_str()),
                    entered_at: now_sec,
                    entered_at_ns: now_ns,
                })
                .collect();
            tx.rules()
                .replace_house_rules(&new_rules, Some(loaded_by.as_str()), now_sec)?;
        }
        let after_grants = tx.grants().active()?;
        let after_rules = tx.rules().active()?;
        loaded.warnings = binding::seat_size_warnings_for(version, &roster, &after_rules);

        let after_classes = catalog::with_house(&file.classes);
        let notified = notify_changed_group(
            tx,
            version,
            &Audience {
                roster: &roster,
                joined: &joined,
                classes: &after_classes,
            },
            &before,
            &after_grants,
            &Change::Load {
                entries: loaded.grants,
                classes: loaded.classes,
            },
            Notifier {
                seat: loaded_by.as_str(),
                terminal: matches!(caller, Caller::Admiral),
            },
            now_sec,
        )?;
        loaded.notified.clone_from(&notified);
        Ok((Outcome::Loaded(loaded), notified))
    })
}

/// Returns whether standing withholds match and the count of prior house grant entries.
fn unchanged_grants(entries: &[Entry], active_grants: &[GrantRecord]) -> (bool, usize) {
    let mut held_grants: Vec<_> = active_grants
        .iter()
        .filter(|grant| grant.origin == GrantOrigin::HouseFile)
        .map(grant_record_key)
        .collect();
    let held_count = held_grants.len();
    let mut wanted_grants: Vec<_> = entries.iter().map(grant_entry_key).collect();
    held_grants.sort();
    wanted_grants.sort();
    (held_grants == wanted_grants, held_count)
}

/// Returns whether standing house rules match and the count of prior house rules.
fn unchanged_rules(rules: &[RuleEntry], active_rules: &[RuleRecord]) -> (bool, usize) {
    let held_rules: Vec<_> = active_rules
        .iter()
        .filter(|rule| rule.origin == RuleOrigin::House)
        .map(rule_record_key)
        .collect();
    let held_count = held_rules.len();
    let wanted_rules: Vec<_> = rules.iter().map(rule_entry_key).collect();
    (held_rules == wanted_rules, held_count)
}

fn grant_record_key(grant: &GrantRecord) -> GrantKey<'_> {
    (
        grant.effect.as_str(),
        grant.target_kind.as_str(),
        &grant.target,
        &grant.class,
        &grant.workspace,
        grant.limit.as_deref(),
        &grant.source,
    )
}

fn grant_entry_key(entry: &Entry) -> GrantKey<'_> {
    (
        entry.effect.as_str(),
        entry.target_kind.as_str(),
        &entry.target,
        &entry.class,
        &entry.workspace,
        entry.limit.as_deref(),
        &entry.source,
    )
}

fn rule_record_key(rule: &RuleRecord) -> RuleKey<'_> {
    (
        &rule.id,
        &rule.rule,
        &rule.to,
        &rule.workspaces,
        &rule.about,
        &rule.source,
        &rule.supersedes,
        &rule.instead_of,
        &rule.beside,
        rule.enforced_by.as_deref(),
    )
}

fn rule_entry_key(entry: &RuleEntry) -> RuleKey<'_> {
    (
        &entry.id,
        &entry.rule,
        &entry.to,
        &entry.workspaces,
        &entry.about,
        &entry.source,
        &entry.supersedes,
        &entry.instead_of,
        &entry.beside,
        entry.enforced_by.as_deref(),
    )
}
