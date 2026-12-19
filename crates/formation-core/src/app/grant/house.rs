//! The house catalog file: wire format (versions 1, 2 and 3), version check and validation.
//!
//! Version 1 holds standing withholds plus added authority classes. Version 2 extends
//! the same document into the house catalog by adding declared subjects and standing rules.
//! Version 3 adds shared seat procedure steps and role/phase/scope procedure bindings.

use cw_base::{Error, Kind};
use formation_store::contract::{
    ADMIRAL, GrantEffect, GrantTargetKind, HouseClass, HouseSubject, ProcedureBindingInput,
    ProcedureEvidenceMode, ProcedurePhase, ProcedureScope, ProcedureStepInput, bounded_identifier,
};
use formation_store::{Role, RosterSeat};
use serde::Deserialize;
use std::collections::{BTreeSet, HashSet};

use super::catalog::{self, CATALOG, ClassSpec, DefaultHolder};
use super::rule::{self, ALL_WORKSPACES};

const VERSION_ONE: u32 = 1;

const VERSION_TWO: u32 = 2;

const VERSION_THREE: u32 = 3;

const MAX_CLASSES: usize = 64;

const MAX_ENTRIES: usize = 256;

const MAX_SUBJECTS: usize = 64;

const MAX_RULES: usize = 256;

const MAX_PROCEDURE_STEPS: usize = 128;

const MAX_PROCEDURES: usize = 128;

const MAX_PROCEDURE_STEP_REFS: usize = 64;

const MAX_TEXT_LEN: usize = 4096;

const MAX_RULE_CHARS: usize = 240;

const MAX_RULE_SUBJECTS: usize = 3;

/// Maximum workspaces a single rule may name (use `all` for every workspace).
pub const MAX_RULE_WORKSPACES: usize = 32;

#[derive(Deserialize)]
struct Probe {
    version: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireV1 {
    #[serde(default)]
    classes: Vec<WireClass>,
    #[serde(default)]
    remove_classes: Vec<String>,
    #[serde(default)]
    grants: Vec<WireGrant>,
    #[serde(rename = "version")]
    _version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireV2 {
    #[serde(default)]
    classes: Vec<WireClass>,
    #[serde(default)]
    remove_classes: Vec<String>,
    #[serde(default)]
    subjects: Vec<WireSubject>,
    #[serde(default)]
    grants: Vec<WireGrant>,
    #[serde(default)]
    rules: Vec<WireRule>,
    #[serde(rename = "version")]
    _version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireV3 {
    #[serde(default)]
    classes: Vec<WireClass>,
    #[serde(default)]
    remove_classes: Vec<String>,
    #[serde(default)]
    subjects: Vec<WireSubject>,
    #[serde(default)]
    grants: Vec<WireGrant>,
    #[serde(default)]
    rules: Vec<WireRule>,
    #[serde(default)]
    procedure_steps: Vec<WireProcedureStep>,
    #[serde(default)]
    procedures: Vec<WireProcedure>,
    #[serde(rename = "version")]
    _version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireProcedureStep {
    id: String,
    instructions: String,
    evidence: String,
    reader: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireProcedure {
    role: String,
    phase: String,
    scope: String,
    steps: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireClass {
    name: String,
    covers: String,
    holder: Option<String>,
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireSubject {
    name: String,
    covers: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireGrant {
    effect: WireEffect,
    to: String,
    class: String,
    workspace: Option<String>,
    limit: Option<String>,
    source: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum WireEffect {
    Grant,
    Withhold,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireScope {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRule {
    id: String,
    rule: String,
    to: WireScope,
    workspace: Option<WireScope>,
    about: Vec<String>,
    source: String,
    #[serde(default)]
    supersedes: Vec<String>,
    #[serde(default)]
    instead_of: Vec<String>,
    #[serde(default)]
    beside: Vec<String>,
    enforced_by: Option<String>,
}

struct WireDoc {
    version: u32,
    classes: Vec<WireClass>,
    remove_classes: Vec<String>,
    subjects: Vec<WireSubject>,
    grants: Vec<WireGrant>,
    rules: Vec<WireRule>,
    procedure_steps: Vec<WireProcedureStep>,
    procedures: Vec<WireProcedure>,
}

/// Summary of an offline `house check` pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedHouse {
    /// The file version that was read.
    pub version: u32,
    /// Classes the catalog adds.
    pub classes: usize,
    /// Subjects the catalog declares.
    pub subjects: usize,
    /// Standing withholds the catalog holds.
    pub grants: usize,
    /// Standing rules the catalog holds.
    pub rules: usize,
    /// Shared procedure steps the catalog defines (version 3).
    pub procedure_steps: usize,
    /// Role/phase/scope procedure bindings the catalog holds (version 3).
    pub procedures: usize,
}

/// One validated standing withhold, ready to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) effect: GrantEffect,
    pub(super) target_kind: GrantTargetKind,
    pub(super) target: String,
    pub(super) class: String,
    pub(super) workspace: String,
    pub(super) limit: Option<String>,
    pub(super) source: String,
}

/// One validated standing rule, ready to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RuleEntry {
    pub(super) id: String,
    pub(super) rule: String,
    pub(super) to: Vec<String>,
    pub(super) workspaces: Vec<String>,
    pub(super) about: Vec<String>,
    pub(super) source: String,
    pub(super) supersedes: Vec<String>,
    pub(super) instead_of: Vec<String>,
    pub(super) beside: Vec<String>,
    pub(super) enforced_by: Option<String>,
}

/// A validated house catalog.
#[derive(Debug)]
pub(super) struct HouseFile {
    pub(super) version: u32,
    pub(super) classes: Vec<HouseClass>,
    pub(super) subjects: Vec<HouseSubject>,
    pub(super) entries: Vec<Entry>,
    pub(super) rules: Vec<RuleEntry>,
    pub(super) procedure_steps: Vec<ProcedureStepInput>,
    pub(super) procedures: Vec<ProcedureBindingInput>,
}

/// A decoded but not yet validated house catalog.
pub(super) struct Decoded(WireDoc);

impl Decoded {
    /// Validate every entry against the catalog and the applied roster.
    pub(super) fn validate(self, roster: &[RosterSeat]) -> Result<HouseFile, Error> {
        self.validate_with(Some(roster))
    }

    /// Validate every entry offline without a room or roster.
    pub(super) fn validate_offline(self) -> Result<HouseFile, Error> {
        self.validate_with(None)
    }

    fn validate_with(self, roster: Option<&[RosterSeat]>) -> Result<HouseFile, Error> {
        let wire = self.0;
        if !wire.remove_classes.is_empty() {
            return Err(rule::refused(
                "class_not_removable",
                "a house catalog may add a class and may not remove one",
            ));
        }
        if wire.classes.len() > MAX_CLASSES
            || wire.grants.len() > MAX_ENTRIES
            || wire.subjects.len() > MAX_SUBJECTS
            || wire.rules.len() > MAX_RULES
            || wire.procedure_steps.len() > MAX_PROCEDURE_STEPS
            || wire.procedures.len() > MAX_PROCEDURES
        {
            return Err(rule::refused(
                "grants_file_too_large",
                format!(
                    "a house catalog holds at most {MAX_CLASSES} classes, \
                     {MAX_SUBJECTS} subjects, {MAX_ENTRIES} grants, {MAX_RULES} rules, \
                     {MAX_PROCEDURE_STEPS} procedure steps and {MAX_PROCEDURES} procedures"
                ),
            ));
        }
        let classes = classes(wire.classes)?;
        let subjects = subjects(wire.subjects)?;
        let known_classes = catalog::with_house(&classes);
        let entries = entries(wire.grants, &known_classes, roster)?;
        let rules = rules(wire.rules, &subjects, roster)?;
        let procedure_steps = procedure_steps(wire.procedure_steps)?;
        let procedures = procedures(wire.procedures, &procedure_steps)?;
        Ok(HouseFile {
            version: wire.version,
            classes,
            subjects,
            entries,
            rules,
            procedure_steps,
            procedures,
        })
    }
}

/// Decode and validate a house catalog offline.
pub(super) fn check(bytes: &[u8]) -> Result<CheckedHouse, Error> {
    let file = decode(bytes)?.validate_offline()?;
    Ok(CheckedHouse {
        version: file.version,
        classes: file.classes.len(),
        subjects: file.subjects.len(),
        grants: file.entries.len(),
        rules: file.rules.len(),
        procedure_steps: file.procedure_steps.len(),
        procedures: file.procedures.len(),
    })
}

/// Decode the bytes and refuse an unknown version or a malformed document.
pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, Error> {
    // JSON objects start with `{`; all other input is parsed as TOML. This keeps
    // JSON diagnostics and duplicate-field handling on the existing path.
    let first = bytes
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace());
    let json = first.is_none() || first == Some(b'{') || bytes.trim_ascii() == b"[]";
    let probe: Probe = parse(bytes, json)?;
    let version = match probe.version.as_ref().and_then(serde_json::Value::as_u64) {
        Some(1) => VERSION_ONE,
        Some(2) => VERSION_TWO,
        Some(3) => VERSION_THREE,
        _ => {
            let seen = probe
                .version
                .map_or_else(|| "missing".to_owned(), |value| value.to_string());
            return Err(unknown_version(&seen));
        }
    };
    let doc = match version {
        VERSION_ONE => {
            let wire: WireV1 = parse(bytes, json)?;
            WireDoc {
                version,
                classes: wire.classes,
                remove_classes: wire.remove_classes,
                subjects: Vec::new(),
                grants: wire.grants,
                rules: Vec::new(),
                procedure_steps: Vec::new(),
                procedures: Vec::new(),
            }
        }
        VERSION_TWO => {
            let wire: WireV2 = parse(bytes, json)?;
            WireDoc {
                version,
                classes: wire.classes,
                remove_classes: wire.remove_classes,
                subjects: wire.subjects,
                grants: wire.grants,
                rules: wire.rules,
                procedure_steps: Vec::new(),
                procedures: Vec::new(),
            }
        }
        VERSION_THREE => {
            let wire: WireV3 = parse(bytes, json)?;
            WireDoc {
                version,
                classes: wire.classes,
                remove_classes: wire.remove_classes,
                subjects: wire.subjects,
                grants: wire.grants,
                rules: wire.rules,
                procedure_steps: wire.procedure_steps,
                procedures: wire.procedures,
            }
        }
        _ => unreachable!(),
    };
    Ok(Decoded(doc))
}

fn classes(wire: Vec<WireClass>) -> Result<Vec<HouseClass>, Error> {
    let mut seen = BTreeSet::new();
    let mut classes = Vec::new();
    for class in wire {
        if !bounded_identifier(&class.name) {
            return Err(rule::refused(
                "invalid_class",
                "invalid class name (use 1-96 ASCII letters, digits, hyphens or underscores)",
            ));
        }
        if CATALOG.iter().any(|spec| spec.name == class.name) || !seen.insert(class.name.clone()) {
            return Err(rule::refused(
                "class_exists",
                format!(
                    "class `{}` already exists; a house file adds classes and cannot change one",
                    class.name
                ),
            ));
        }
        let holder = class.holder.unwrap_or_else(|| "admiral".to_owned());
        if DefaultHolder::from_wire(&holder).is_none() {
            return Err(rule::refused(
                "invalid_class",
                format!(
                    "class `{}` names holder `{holder}`; use `admiral` or `nobody`",
                    class.name
                ),
            ));
        }
        if !matches!(holder.as_str(), "admiral" | "nobody") {
            return Err(rule::refused(
                "standing_grant_removed",
                "house classes can only name admiral or nobody as holder; use grant add for a day grant",
            ));
        }
        let covers = text(&class.covers, "`covers`", "invalid_class")?;
        let note = class
            .note
            .as_deref()
            .map(|note| text(note, "`note`", "invalid_class"))
            .transpose()?;
        classes.push(HouseClass {
            name: class.name,
            covers,
            holder,
            note,
        });
    }
    classes.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(classes)
}

fn subjects(wire: Vec<WireSubject>) -> Result<Vec<HouseSubject>, Error> {
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    for subject in wire {
        if !bounded_identifier(&subject.name) {
            return Err(rule::refused(
                "invalid_subject",
                "invalid subject name (use 1-96 ASCII letters, digits, hyphens or underscores)",
            ));
        }
        if !seen.insert(subject.name.clone()) {
            return Err(rule::refused(
                "subject_exists",
                format!("subject `{}` is declared more than once", subject.name),
            ));
        }
        let covers = text(&subject.covers, "`covers`", "invalid_subject")?;
        list.push(HouseSubject {
            name: subject.name,
            covers,
        });
    }
    list.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(list)
}

fn resolve_catalog_holder(
    to: &str,
    roster: &[RosterSeat],
) -> Result<(GrantTargetKind, String), Error> {
    rule::resolve_holder(to, roster).map_err(|error| {
        if error.code() == "unknown_seat" {
            rule::refused("unknown_holder", error.to_string())
        } else {
            error
        }
    })
}

fn entries(
    wire: Vec<WireGrant>,
    known: &[ClassSpec<'_>],
    roster: Option<&[RosterSeat]>,
) -> Result<Vec<Entry>, Error> {
    let mut entries: Vec<Entry> = Vec::new();
    for grant in wire {
        rule::validate_class_for_mutation(&grant.class, known)?;
        let workspace =
            rule::validate_workspace(grant.workspace.as_deref().unwrap_or(ALL_WORKSPACES))?;
        let limit = rule::validate_limit(grant.limit.as_deref())?;
        let source = rule::validate_source(&grant.source)?;
        if grant.to == ADMIRAL {
            return Err(rule::refused(
                "unknown_holder",
                format!(
                    "grant holder `{ADMIRAL}` is reserved and can never be a rank or a seat; name a rank (chief, captain, ...) or a seat name"
                ),
            ));
        }
        let (target_kind, target) = match roster {
            Some(seats) => resolve_catalog_holder(&grant.to, seats)?,
            None => match resolve_catalog_holder(&grant.to, &[]) {
                Ok(holder) => holder,
                Err(_) if bounded_identifier(&grant.to) => {
                    (GrantTargetKind::Seat, grant.to.clone())
                }
                Err(error) => return Err(error),
            },
        };
        let entry = Entry {
            effect: match grant.effect {
                WireEffect::Grant => {
                    return Err(rule::refused(
                        "standing_grant_removed",
                        "house catalogs may only withhold authority; remove the grant and use grant add for an explicit day grant",
                    ));
                }
                WireEffect::Withhold => GrantEffect::Withhold,
            },
            target_kind,
            target,
            class: grant.class,
            workspace: workspace.to_owned(),
            limit: limit.map(str::to_owned),
            source: source.to_owned(),
        };
        if !entries.contains(&entry) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

fn rules(
    wire: Vec<WireRule>,
    declared_subjects: &[HouseSubject],
    roster: Option<&[RosterSeat]>,
) -> Result<Vec<RuleEntry>, Error> {
    let subject_set: HashSet<&str> = declared_subjects
        .iter()
        .map(|subject| subject.name.as_str())
        .collect();
    let mut seen_ids = HashSet::new();
    let mut entries = Vec::with_capacity(wire.len());

    for item in wire {
        if !bounded_identifier(&item.id) {
            return Err(rule::refused(
                "invalid_rule",
                "invalid rule id (use 1-96 ASCII letters, digits, hyphens or underscores)",
            ));
        }
        if !seen_ids.insert(item.id.clone()) {
            return Err(rule::refused(
                "rule_exists",
                format!("rule `{}` is declared more than once", item.id),
            ));
        }
        let rule_text = validate_rule_text(&item.id, &item.rule)?;
        let to = validate_rule_targets(&item.id, item.to, roster)?;
        let workspaces = validate_rule_workspaces(&item.id, item.workspace)?;
        let about = validate_rule_about(&item.id, item.about, &subject_set, declared_subjects)?;
        let source = rule::validate_source(&item.source)?.to_owned();
        let supersedes = validate_rule_refs(&item.id, "supersedes", item.supersedes)?;
        let instead_of = validate_rule_refs(&item.id, "instead_of", item.instead_of)?;
        let beside = validate_rule_refs(&item.id, "beside", item.beside)?;
        let enforced_by = item
            .enforced_by
            .as_deref()
            .map(|value| text(value, "`enforced_by`", "invalid_rule"))
            .transpose()?;

        entries.push(RuleEntry {
            id: item.id,
            rule: rule_text,
            to,
            workspaces,
            about,
            source,
            supersedes,
            instead_of,
            beside,
            enforced_by,
        });
    }
    Ok(entries)
}

fn validate_rule_text(id: &str, raw: &str) -> Result<String, Error> {
    if contains_line_break(raw) {
        return Err(rule::refused(
            "rule_too_long",
            format!("rule `{id}` must be one line of at most {MAX_RULE_CHARS} characters"),
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(rule::refused(
            "invalid_rule",
            format!("rule `{id}` text cannot be empty"),
        ));
    }
    if trimmed.chars().count() > MAX_RULE_CHARS {
        return Err(rule::refused(
            "rule_too_long",
            format!("rule `{id}` exceeds {MAX_RULE_CHARS} characters"),
        ));
    }
    Ok(trimmed.to_owned())
}

fn contains_line_break(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
        )
    })
}

fn validate_rule_targets(
    id: &str,
    scope: WireScope,
    roster: Option<&[RosterSeat]>,
) -> Result<Vec<String>, Error> {
    let raw = match scope {
        WireScope::One(value) if value == ALL_WORKSPACES => {
            return Ok(vec![ALL_WORKSPACES.to_owned()]);
        }
        WireScope::One(_) => {
            return Err(rule::refused(
                "invalid_rule",
                format!("rule `{id}` `to` must be `all` or a non-empty list of ranks or seats"),
            ));
        }
        WireScope::Many(values) => values,
    };
    if raw.is_empty() {
        return Err(rule::refused(
            "invalid_rule",
            format!("rule `{id}` `to` cannot be empty"),
        ));
    }
    if raw.len() == 1 && raw[0] == ALL_WORKSPACES {
        return Ok(vec![ALL_WORKSPACES.to_owned()]);
    }
    if raw.iter().any(|item| item == ALL_WORKSPACES) {
        return Err(rule::refused(
            "invalid_rule",
            format!("rule `{id}` `to` cannot combine `all` with named ranks or seats"),
        ));
    }
    let mut targets = Vec::with_capacity(raw.len());
    for target in raw {
        if !bounded_identifier(&target) {
            return Err(rule::refused(
                "unknown_rank",
                format!("rule `{id}` names unknown rank or seat `{target}`"),
            ));
        }
        let known_rank = Role::from_wire(&target).is_some();
        let known_seat = roster.is_some_and(|seats| seats.iter().any(|seat| seat.name == target));
        if target == ADMIRAL {
            return Err(rule::refused(
                "unknown_rank",
                format!(
                    "rule `{id}` `to` names `{ADMIRAL}`, which is reserved and can never be a rank or a seat; name a rank (chief, captain, ...) or a seat name"
                ),
            ));
        }
        if roster.is_some() && !known_rank && !known_seat {
            return Err(rule::refused(
                "unknown_rank",
                format!(
                    "rule `{id}` names `{target}`, which is not a known rank or a seat in the applied roster"
                ),
            ));
        }
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    Ok(targets)
}

fn validate_rule_workspaces(id: &str, scope: Option<WireScope>) -> Result<Vec<String>, Error> {
    let Some(scope) = scope else {
        return Ok(vec![ALL_WORKSPACES.to_owned()]);
    };
    let raw = match scope {
        WireScope::One(value) if value == ALL_WORKSPACES => {
            return Ok(vec![ALL_WORKSPACES.to_owned()]);
        }
        WireScope::One(_) => {
            return Err(rule::refused(
                "invalid_workspace",
                format!("rule `{id}` `workspace` must be `all` or a non-empty list of workspaces"),
            ));
        }
        WireScope::Many(values) => values,
    };
    if raw.is_empty() {
        return Err(rule::refused(
            "invalid_workspace",
            format!("rule `{id}` `workspace` cannot be empty"),
        ));
    }
    if raw.len() == 1 && raw[0] == ALL_WORKSPACES {
        return Ok(vec![ALL_WORKSPACES.to_owned()]);
    }
    if raw.len() > MAX_RULE_WORKSPACES {
        return Err(rule::refused(
            "invalid_workspace",
            format!(
                "rule `{id}` `workspace` must name 1 to {MAX_RULE_WORKSPACES} workspaces (or `all`)"
            ),
        ));
    }
    if raw.iter().any(|item| item == ALL_WORKSPACES) {
        return Err(rule::refused(
            "invalid_workspace",
            format!("rule `{id}` `workspace` cannot combine `all` with named workspaces"),
        ));
    }
    let mut workspaces = Vec::with_capacity(raw.len());
    for ws in raw {
        if !bounded_identifier(&ws) {
            return Err(rule::refused(
                "invalid_workspace",
                format!(
                    "rule `{id}` names invalid workspace `{ws}` \
                     (use `all` or 1-96 ASCII letters, digits, hyphens or underscores)"
                ),
            ));
        }
        if !workspaces.contains(&ws) {
            workspaces.push(ws);
        }
    }
    Ok(workspaces)
}

fn validate_rule_about(
    id: &str,
    raw: Vec<String>,
    known: &HashSet<&str>,
    declared: &[HouseSubject],
) -> Result<Vec<String>, Error> {
    if raw.is_empty() || raw.len() > MAX_RULE_SUBJECTS {
        return Err(rule::refused(
            "invalid_rule",
            format!("rule `{id}` `about` must name 1 to {MAX_RULE_SUBJECTS} subjects"),
        ));
    }
    let mut about = Vec::with_capacity(raw.len());
    for subject in raw {
        if !known.contains(subject.as_str()) {
            let message = if declared.is_empty() {
                format!(
                    "rule `{id}` names undeclared subject `{subject}`; \
                     declare subjects in the catalog's `subjects` list"
                )
            } else {
                let names = declared
                    .iter()
                    .map(|item| item.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "rule `{id}` names undeclared subject `{subject}`; declared subjects: {names}"
                )
            };
            return Err(rule::refused("unknown_subject", message));
        }
        if !about.contains(&subject) {
            about.push(subject);
        }
    }
    Ok(about)
}

fn validate_rule_refs(id: &str, field: &str, raw: Vec<String>) -> Result<Vec<String>, Error> {
    let mut refs = Vec::with_capacity(raw.len());
    for target in raw {
        if !bounded_identifier(&target) {
            return Err(rule::refused(
                "invalid_rule",
                format!("rule `{id}` `{field}` names invalid rule id `{target}`"),
            ));
        }
        if target == id {
            return Err(rule::refused(
                "invalid_rule",
                format!("rule `{id}` `{field}` cannot name itself"),
            ));
        }
        if !refs.contains(&target) {
            refs.push(target);
        }
    }
    Ok(refs)
}

fn text(value: &str, field: &str, code: &'static str) -> Result<String, Error> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_TEXT_LEN {
        return Err(rule::refused(
            code,
            format!("{field} must hold 1-{MAX_TEXT_LEN} bytes"),
        ));
    }
    Ok(trimmed.to_owned())
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8], json: bool) -> Result<T, Error> {
    if json {
        serde_json::from_slice(bytes)
            .map_err(|error| Error::new(Kind::Usage, "invalid_grants_file", error))
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|error| Error::new(Kind::Usage, "invalid_grants_file", error))?;
        toml::from_str(text).map_err(|error| Error::new(Kind::Usage, "invalid_grants_file", error))
    }
}

fn procedure_steps(wire: Vec<WireProcedureStep>) -> Result<Vec<ProcedureStepInput>, Error> {
    let mut seen = HashSet::with_capacity(wire.len());
    let mut steps = Vec::with_capacity(wire.len());
    for item in wire {
        if !bounded_identifier(&item.id) {
            return Err(rule::refused(
                "invalid_procedure_step",
                "invalid procedure step id (use 1-96 ASCII letters, digits, hyphens or underscores)",
            ));
        }
        if !seen.insert(item.id.clone()) {
            return Err(rule::refused(
                "procedure_step_exists",
                format!("procedure step `{}` is declared more than once", item.id),
            ));
        }
        let instructions = text(
            &item.instructions,
            "`instructions`",
            "invalid_procedure_step",
        )?;
        let evidence = ProcedureEvidenceMode::from_wire(&item.evidence).ok_or_else(|| {
            rule::refused(
                "invalid_procedure_step",
                format!(
                    "procedure step `{}` has unknown evidence mode `{}`; \
                     use `self_report`, `independent_reader` or `peer_review`",
                    item.id, item.evidence
                ),
            )
        })?;
        let reader = match (evidence, item.reader) {
            (ProcedureEvidenceMode::IndependentReader, Some(reader)) => {
                if !bounded_identifier(&reader) {
                    return Err(rule::refused(
                        "invalid_procedure_step",
                        format!(
                            "procedure step `{}` names invalid reader id `{reader}` \
                             (use 1-96 ASCII letters, digits, hyphens or underscores)",
                            item.id
                        ),
                    ));
                }
                Some(reader)
            }
            (ProcedureEvidenceMode::IndependentReader, None) => {
                return Err(rule::refused(
                    "invalid_procedure_step",
                    format!(
                        "procedure step `{}` requires a `reader` identifier for \
                         `independent_reader` evidence",
                        item.id
                    ),
                ));
            }
            (ProcedureEvidenceMode::SelfReport | ProcedureEvidenceMode::PeerReview, Some(_)) => {
                return Err(rule::refused(
                    "invalid_procedure_step",
                    format!(
                        "procedure step `{}` may only set `reader` when `evidence` is \
                         `independent_reader`",
                        item.id
                    ),
                ));
            }
            (ProcedureEvidenceMode::SelfReport | ProcedureEvidenceMode::PeerReview, None) => None,
        };
        steps.push(ProcedureStepInput {
            id: item.id,
            instructions,
            evidence,
            reader,
        });
    }
    Ok(steps)
}

fn procedures(
    wire: Vec<WireProcedure>,
    declared_steps: &[ProcedureStepInput],
) -> Result<Vec<ProcedureBindingInput>, Error> {
    let step_ids: HashSet<&str> = declared_steps.iter().map(|step| step.id.as_str()).collect();
    let mut seen_obligations: HashSet<(Role, ProcedurePhase, ProcedureScope, String)> =
        HashSet::new();
    let mut bindings = Vec::with_capacity(wire.len());
    for item in wire {
        let role = Role::from_wire(&item.role).ok_or_else(|| {
            rule::refused(
                "invalid_procedure",
                format!(
                    "procedure names unknown role `{}`; use a known roster role \
                     (chief, aide, captain, lieutenant, sergeant, sentry, specialist, \
                     advisor, worker)",
                    item.role
                ),
            )
        })?;
        let phase = ProcedurePhase::from_wire(&item.phase).ok_or_else(|| {
            rule::refused(
                "invalid_procedure",
                format!(
                    "procedure for role `{}` names unknown phase `{}`; use `start` or `close`",
                    role.as_str(),
                    item.phase
                ),
            )
        })?;
        let scope = ProcedureScope::from_wire(&item.scope).ok_or_else(|| {
            rule::refused(
                "invalid_procedure",
                format!(
                    "procedure for role `{}` phase `{}` names unknown scope `{}`; \
                     use `seat` or `assigned_workspaces`",
                    role.as_str(),
                    phase.as_str(),
                    item.scope
                ),
            )
        })?;
        if item.steps.is_empty() || item.steps.len() > MAX_PROCEDURE_STEP_REFS {
            return Err(rule::refused(
                "invalid_procedure",
                format!(
                    "procedure for role `{}` phase `{}` must name 1 to {MAX_PROCEDURE_STEP_REFS} steps",
                    role.as_str(),
                    phase.as_str()
                ),
            ));
        }
        for step_id in &item.steps {
            if !step_ids.contains(step_id.as_str()) {
                return Err(rule::refused(
                    "unknown_procedure_step",
                    format!(
                        "procedure for role `{}` phase `{}` references undeclared step `{step_id}`",
                        role.as_str(),
                        phase.as_str()
                    ),
                ));
            }
            if !seen_obligations.insert((role, phase, scope, step_id.clone())) {
                return Err(rule::refused(
                    "duplicate_procedure_obligation",
                    format!(
                        "procedure for role `{}` phase `{}` scope `{}` duplicates step `{step_id}`",
                        role.as_str(),
                        phase.as_str(),
                        scope.as_str()
                    ),
                ));
            }
        }
        bindings.push(ProcedureBindingInput {
            role,
            phase,
            scope,
            steps: item.steps,
        });
    }
    Ok(bindings)
}

fn unknown_version(seen: &str) -> Error {
    rule::refused(
        "unknown_grants_version",
        format!(
            "house catalog version {seen} is not supported; \
             this build reads version {VERSION_ONE}, {VERSION_TWO} or {VERSION_THREE}"
        ),
    )
}
