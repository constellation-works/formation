//! `house load` (and its alias `grant load`): replace the room's house catalog together.

use cw_base::{Error, Kind};
use formation_store::Store;
use formation_store::contract::{
    GrantLifetime, GrantOrigin, GrantRecord, NewGrant, NewRule, ProcedureBindingInput,
    ProcedureBindingRecord, ProcedureCatalogUpdate, ProcedureStepInput, ProcedureStepRecord,
    RuleLifetime, RuleOrigin, RuleRecord,
};
use std::collections::HashSet;

use super::binding::{self, RuleListWarning};
use super::house::{self, Entry, RuleEntry};
use super::{
    Audience, Change, Notifier, Outcome, catalog, notify_changed, require_joined_caller_tx,
    require_room_authority_tx, require_roster_tx, snapshot_effective,
};
use crate::app::procedure::reload;
use crate::composition::Caller;

/// What a `house load` / `grant load` changed.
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
    /// Shared procedure steps the catalog holds (version 3).
    pub procedure_steps: usize,
    /// Role/phase/scope procedure bindings the catalog holds (version 3).
    pub procedures: usize,
    /// Earlier house grant entries this load replaced.
    pub replaced: usize,
    /// Earlier house rules this load replaced.
    pub rules_replaced: usize,
    /// Earlier procedure steps this load replaced.
    pub procedure_steps_replaced: usize,
    /// Earlier procedure bindings this load replaced.
    pub procedures_replaced: usize,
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
        let roster = require_roster_tx(tx)?;
        let loaded_by = require_joined_caller_tx(tx, caller, &roster)?;
        require_room_authority_tx(tx, caller, &loaded_by, action)?;
        let file = decoded.validate(&roster)?;

        let before_house = tx.grants().house_classes()?;
        let before_grants = tx.grants().active()?;
        let before_subjects = tx.rules().subjects()?;
        let before_rules = tx.rules().active()?;
        let before_steps = tx.procedures().active_steps()?;
        let before_bindings = tx.procedures().active_bindings()?;
        let held_grants = before_grants
            .iter()
            .filter(|grant| grant.origin == GrantOrigin::HouseFile)
            .count();
        let held_rules = before_rules
            .iter()
            .filter(|rule| rule.origin == RuleOrigin::House)
            .count();
        let held_steps = before_steps.len();
        let held_procedures = before_bindings.len();
        let unstaffed = binding::unstaffed_workspaces(&roster, &file.rules);
        let mut loaded = Loaded {
            version: file.version,
            classes: file.classes.len(),
            subjects: file.subjects.len(),
            grants: file.entries.len(),
            rules: file.rules.len(),
            procedure_steps: file.procedure_steps.len(),
            procedures: file.procedures.len(),
            replaced: held_grants,
            rules_replaced: held_rules,
            procedure_steps_replaced: held_steps,
            procedures_replaced: held_procedures,
            unchanged: false,
            notified: Vec::new(),
            unstaffed_workspaces: unstaffed,
            warnings: Vec::new(),
        };
        let grants_unchanged = unchanged_grants(&file.entries, &before_grants);
        let rules_unchanged = unchanged_rules(&file.rules, &before_rules);
        let procedures_unchanged = unchanged_procedures(
            &file.procedure_steps,
            &file.procedures,
            &before_steps,
            &before_bindings,
        );
        if grants_unchanged {
            loaded.replaced = 0;
        }
        if rules_unchanged {
            loaded.rules_replaced = 0;
        }
        if procedures_unchanged {
            loaded.procedure_steps_replaced = 0;
            loaded.procedures_replaced = 0;
        }
        if grants_unchanged
            && rules_unchanged
            && procedures_unchanged
            && file.classes == before_house
            && file.subjects == before_subjects
        {
            loaded.unchanged = true;
            loaded.warnings = binding::seat_size_warnings(&roster, &before_rules);
            return Ok((Outcome::Loaded(loaded), Vec::new()));
        }

        let joined: HashSet<String> = tx.seats().all_names()?.into_iter().collect();
        let before_classes = catalog::with_house(&before_house);
        let before = snapshot_effective(&roster, &joined, &before_grants, &before_classes);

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
        let mut notices = std::collections::HashMap::new();
        if !procedures_unchanged {
            let plans = reload::plans(tx, &roster)?;
            tx.procedures().replace_catalog(&ProcedureCatalogUpdate {
                catalog_version: file.version,
                steps: &file.procedure_steps,
                bindings: &file.procedures,
                loaded_by: Some(loaded_by.as_str()),
                loaded_at: now_sec,
                loaded_at_ns: now_ns,
            })?;
            notices = reload::changes(tx, &plans, &roster, &loaded_by, now_sec)?;
        }

        let after_grants = tx.grants().active()?;
        let after_rules = tx.rules().active()?;
        loaded.warnings = binding::seat_size_warnings(&roster, &after_rules);

        let after_classes = catalog::with_house(&file.classes);
        let notified = notify_changed(
            tx,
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
                notices: &notices,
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

/// Whether the standing withholds match the requested entries.
fn unchanged_grants(entries: &[Entry], active_grants: &[GrantRecord]) -> bool {
    let mut held_grants: Vec<_> = active_grants
        .iter()
        .filter(|grant| grant.origin == GrantOrigin::HouseFile)
        .map(grant_record_key)
        .collect();
    let mut wanted_grants: Vec<_> = entries.iter().map(grant_entry_key).collect();
    held_grants.sort();
    wanted_grants.sort();
    held_grants == wanted_grants
}

/// Whether the standing house rules match the requested entries.
fn unchanged_rules(rules: &[RuleEntry], active_rules: &[RuleRecord]) -> bool {
    let held_rules: Vec<_> = active_rules
        .iter()
        .filter(|rule| rule.origin == RuleOrigin::House)
        .map(rule_record_key)
        .collect();
    let wanted_rules: Vec<_> = rules.iter().map(rule_entry_key).collect();
    held_rules == wanted_rules
}

/// Whether the active procedure steps and bindings match the requested entries in catalog order.
fn unchanged_procedures(
    steps: &[ProcedureStepInput],
    bindings: &[ProcedureBindingInput],
    active_steps: &[ProcedureStepRecord],
    active_bindings: &[ProcedureBindingRecord],
) -> bool {
    if steps.len() != active_steps.len() || bindings.len() != active_bindings.len() {
        return false;
    }
    let steps_match = steps.iter().zip(active_steps).all(|(wanted, held)| {
        wanted.id == held.id
            && wanted.instructions == held.instructions
            && wanted.evidence == held.evidence
            && wanted.reader == held.reader
    });
    if !steps_match {
        return false;
    }
    bindings.iter().zip(active_bindings).all(|(wanted, held)| {
        wanted.role == held.role
            && wanted.phase == held.phase
            && wanted.scope == held.scope
            && wanted.steps.len() == held.steps.len()
            && wanted
                .steps
                .iter()
                .zip(&held.steps)
                .all(|(step_id, step_ref)| step_id == &step_ref.step_id)
    })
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
