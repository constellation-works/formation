//! Where each provider takes the Formation skill and hooks, and whether its plugin already
//! supplies them.

use cw_base::Error;
use formation_store::contract::HookProvider;
use formation_store::scaffold::{self, Entry};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use super::file::{self, FILE_MODE, SCRIPT_MODE};
use super::hook::{self, Groups};
use super::receipt::{Owned, Receipt, SkippedHook};
use super::uninstall::Command;
use super::{Item, Payload, ProviderReport, ProviderStatus, Status};
use crate::composition::ProviderRoots;

/// Mode for a hook configuration file `init` creates.
const CONFIG_MODE: u32 = 0o600;

/// Plugin identifiers start with this name and an `@marketplace`.
const PLUGIN_PREFIX: &str = "formation@";

/// A provider's hook file that `init` preserved without installing Formation's hooks.
pub(super) struct SkippedHooks {
    /// Path to the preserved hook file.
    pub(super) path: PathBuf,
    /// Why hook installation was skipped.
    pub(super) reason: String,
}

/// Result of reconciling one provider, paired with any unmerged hook file.
pub(super) struct InstallOutcome {
    /// Report emitted for this provider.
    pub(super) report: ProviderReport,
    /// Present when the provider's hook file was preserved unmerged.
    pub(super) skipped_hooks: Option<SkippedHooks>,
}

struct HookMergeOutcome {
    item: Item,
    owned: Groups,
    skipped: Option<SkippedHooks>,
    recovery: Option<SkippedHook>,
}

/// One provider's verified targets.
pub(super) struct Layout {
    /// The directory whose existence enables auto-detection.
    pub(super) detect: PathBuf,
    /// The provider directory under which missing directories may be created.
    pub(super) root: PathBuf,
    /// The skill directory.
    pub(super) skill: PathBuf,
    /// Directory managed as a whole when the payload is a plugin rather than a skill.
    pub(super) plugin_root: Option<PathBuf>,
    /// Root and path of the shared hook document.
    pub(super) hooks: Option<(PathBuf, PathBuf)>,
}

impl Layout {
    fn extra<'a>(&self, payload: &Payload<'a>) -> Vec<(PathBuf, &'a [u8])> {
        match &self.plugin_root {
            Some(plugin) => vec![
                (plugin.join("assets/logo.svg"), payload.antigravity_logo),
                (plugin.join("plugin.json"), payload.antigravity_manifest),
                (plugin.join("hooks.json"), payload.antigravity_hooks),
            ],
            None => Vec::new(),
        }
    }
}

/// Whether `path` is absolute and free of `.` or `..` components, so a legacy relative or
/// ambiguous receipt key is never rebound against the current working directory.
pub(super) fn is_absolute_clean(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
}

/// Retire only files in this installation. Resolve ancestor aliases without
/// following a leaf symlink. An unavailable old profile stays on the receipt.
fn active_file(layout: &Layout, path: &Path) -> bool {
    if !is_absolute_clean(path) {
        return false;
    }
    let owned = layout.plugin_root.as_deref().unwrap_or(&layout.skill);
    let Ok(root) = scaffold::canonical(owned) else {
        return false;
    };
    let Some(mut parent) = path.parent() else {
        return false;
    };
    // A retired directory may already be gone. Only walk through missing
    // components, never through an inaccessible directory or a dangling link.
    loop {
        if let Ok(directory) = scaffold::canonical(parent) {
            return directory.starts_with(&root);
        }
        if !matches!(scaffold::inspect(parent), Ok(Entry::Missing)) {
            return false;
        }
        let Some(ancestor) = parent.parent() else {
            return false;
        };
        parent = ancestor;
    }
}

/// Whether any target `install` would inspect is refused, without writing anything.
///
/// Every target is inspected and every distinct refusal collected. A refused file is
/// treated like a refused provider directory: the caller reports the provider as
/// skipped beside the providers that install, or fails before any write when none can
/// install. A plugin-managed provider is not refused. Internal payload errors are
/// returned as the outer error, not as a refusal.
pub(super) fn refusal(
    layout: &Layout,
    provider: HookProvider,
    payload: &Payload<'_>,
    receipt: &Receipt,
) -> Result<Option<Error>, Error> {
    let name = provider.as_str();
    let previous = receipt.providers.get(name).cloned();
    match plugin_installed(layout, provider, previous.is_some()) {
        Ok(Some(_)) => return Ok(None),
        Ok(None) => {}
        Err(refusal) => return Ok(Some(refusal)),
    }
    let previous = previous.unwrap_or_default();
    embedded(provider, payload)?;
    let mut refusals: Vec<Error> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    if provider == HookProvider::Codex
        && let Some(agents) = layout.root.parent()
        && let Some(refusal) = dir_refusal(agents, &layout.root)
    {
        push_refusal(&mut refusals, &mut seen, refusal);
    }
    for (relative, _) in payload.skill {
        let path = layout.skill.join(relative);
        if let Some(refusal) = target_refusal(&layout.root, &path) {
            push_refusal(&mut refusals, &mut seen, refusal);
        }
    }
    let extra = layout.extra(payload);
    for (path, _) in &extra {
        if let Some(refusal) = target_refusal(&layout.root, path) {
            push_refusal(&mut refusals, &mut seen, refusal);
        }
    }
    let mut targets: Vec<PathBuf> = payload
        .skill
        .iter()
        .map(|(relative, _)| layout.skill.join(relative))
        .collect();
    targets.extend(extra.iter().map(|(path, _)| path.clone()));
    for key in previous.files.keys() {
        let path = Path::new(key);
        let shipped = targets
            .iter()
            .any(|target| target == path || same_path(path, target));
        if !shipped
            && active_file(layout, path)
            && let Err(refusal) = scaffold::inspect(path)
        {
            push_refusal(&mut refusals, &mut seen, refusal);
        }
    }
    if let Some((root, path)) = &layout.hooks
        && let Some(refusal) = target_refusal(root, path)
    {
        push_refusal(&mut refusals, &mut seen, refusal);
    }
    if refusals.is_empty() {
        return Ok(None);
    }
    if refusals.len() == 1 {
        let mut refusals = refusals;
        return Ok(Some(refusals.remove(0)));
    }
    let kind = refusals[0].kind();
    let code = refusals[0].code();
    let message = refusals
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    Ok(Some(Error::new(kind, code, std::io::Error::other(message))))
}

/// Record a preflight refusal once per distinct message, so a directory shared by many
/// targets is named once while every distinct refused path is kept.
fn push_refusal(refusals: &mut Vec<Error>, seen: &mut Vec<String>, refusal: Error) {
    let message = refusal.to_string();
    if !seen.contains(&message) {
        seen.push(message);
        refusals.push(refusal);
    }
}

fn target_refusal(root: &Path, path: &Path) -> Option<Error> {
    if let Some(parent) = path.parent()
        && let Some(refusal) = dir_refusal(root, parent)
    {
        return Some(refusal);
    }
    scaffold::inspect(path).err()
}

pub(super) fn dir_refusal(root: &Path, path: &Path) -> Option<Error> {
    let relative = path.strip_prefix(root).ok()?;
    let mut current = root.to_path_buf();
    match scaffold::inspect(&current) {
        Err(refusal) => return Some(refusal),
        Ok(Entry::Missing) => return None,
        Ok(Entry::Dir) => {}
        Ok(Entry::Link) => return Some(refused_like(&current, "is a symbolic link")),
        Ok(Entry::File { .. } | Entry::Other) => {
            return Some(refused_like(&current, "is not a directory"));
        }
    }
    for part in relative.components() {
        current.push(part);
        match scaffold::inspect(&current) {
            Err(refusal) => return Some(refusal),
            Ok(Entry::Missing) => return None,
            Ok(Entry::Dir) => {}
            Ok(Entry::Link) => return Some(refused_like(&current, "is a symbolic link")),
            Ok(Entry::File { .. } | Entry::Other) => {
                return Some(refused_like(&current, "is not a directory"));
            }
        }
    }
    None
}

fn refused_like(path: &Path, why: &str) -> Error {
    Error::new(
        cw_base::Kind::Refused,
        "init_conflict",
        std::io::Error::other(format!("refusing {}: it {why}", path.display())),
    )
}

/// Reconcile one provider's skill and hooks, updating its receipt entry.
pub(super) fn install(
    layout: &Layout,
    provider: HookProvider,
    payload: &Payload<'_>,
    receipt: &mut Receipt,
) -> Result<InstallOutcome, Error> {
    let name = provider.as_str();
    let previous = receipt.providers.get(name).cloned();
    if let Some(reason) = plugin_installed(layout, provider, previous.is_some())? {
        return Ok(InstallOutcome {
            report: ProviderReport {
                provider,
                status: ProviderStatus::Skipped,
                reason: Some(reason),
                skill: None,
                items: Vec::new(),
            },
            skipped_hooks: None,
        });
    }
    let previous = previous.unwrap_or_default();
    let mut after = Owned::default();
    let mut items = Vec::new();
    let result = reconcile(
        layout,
        embedded(provider, payload)?.as_ref(),
        payload,
        &previous,
        &mut after,
        &mut items,
    );
    let skipped_hooks = match result {
        Ok(skipped) => skipped,
        Err(error) => {
            if !after.files.is_empty() || !after.hooks.is_empty() || !after.skipped_hooks.is_empty()
            {
                let mut merged = previous.clone();
                absorb(&mut merged.files, after.files);
                absorb(&mut merged.hooks, after.hooks);
                absorb(&mut merged.skipped_hooks, after.skipped_hooks);
                receipt.providers.insert(name.to_owned(), merged);
            }
            return Err(error);
        }
    };
    let skill = layout.skill.clone();
    receipt.providers.insert(name.to_owned(), after);
    Ok(InstallOutcome {
        report: ProviderReport {
            provider,
            status: ProviderStatus::Installed,
            reason: None,
            skill: Some(skill),
            items,
        },
        skipped_hooks,
    })
}

fn reconcile(
    layout: &Layout,
    wanted: Option<&Groups>,
    payload: &Payload<'_>,
    previous: &Owned,
    after: &mut Owned,
    items: &mut Vec<Item>,
) -> Result<Option<SkippedHooks>, Error> {
    let mut shipped = Vec::new();
    let mut skipped_hooks = None;
    for (relative, bytes) in payload.skill {
        let path = layout.skill.join(relative);
        let mode = if relative.starts_with("scripts/") {
            SCRIPT_MODE
        } else {
            FILE_MODE
        };
        let key = file::key(&path);
        let old_key = previous_key(&previous.files, &path, &key);
        items.push(file::place(
            &layout.root,
            &path,
            bytes,
            mode,
            old_key.and_then(|old| previous.files.get(old)),
            &mut after.files,
        )?);
        shipped.push(key);
        if let Some(old) = old_key {
            shipped.push(old.clone());
        }
    }
    let antigravity_hooks = layout
        .plugin_root
        .as_ref()
        .map(|plugin| plugin.join("hooks.json"));
    for (path, bytes) in &layout.extra(payload) {
        let key = file::key(path);
        let old_key = previous_key(&previous.files, path, &key);
        let item = file::place(
            &layout.root,
            path,
            bytes,
            FILE_MODE,
            old_key.and_then(|old| previous.files.get(old)),
            &mut after.files,
        )?;
        if antigravity_hooks.as_deref() == Some(path.as_path()) && item.status == Status::Preserved
        {
            skipped_hooks = Some(SkippedHooks {
                path: path.clone(),
                reason: item
                    .detail
                    .clone()
                    .unwrap_or_else(|| String::from("preserved")),
            });
        }
        items.push(item);
        shipped.push(key);
        if let Some(old) = old_key {
            shipped.push(old.clone());
        }
    }
    for (key, owned) in &previous.files {
        if !active_file(layout, Path::new(key)) {
            after.files.insert(key.clone(), owned.clone());
            continue;
        }
        if !shipped.contains(key)
            && !shipped
                .iter()
                .any(|current| same_path(Path::new(key), Path::new(current)))
            && let Some(item) = file::retire(Path::new(key), owned, Command::Confirm)?
        {
            items.push(item);
        }
    }
    for (key, groups) in &previous.hooks {
        if !layout
            .hooks
            .as_ref()
            .is_some_and(|(_, path)| Path::new(key) == path || same_path(Path::new(key), path))
        {
            after.hooks.insert(key.clone(), groups.clone());
        }
    }
    for (key, events) in &previous.skipped_hooks {
        if !layout
            .hooks
            .as_ref()
            .is_some_and(|(_, path)| Path::new(key) == path || same_path(Path::new(key), path))
        {
            after.skipped_hooks.insert(key.clone(), events.clone());
        }
    }
    if let (Some((root, path)), Some(wanted)) = (&layout.hooks, wanted) {
        let key = file::key(path);
        let before = previous_key(&previous.hooks, path, &key)
            .and_then(|old| previous.hooks.get(old))
            .cloned()
            .unwrap_or_default();
        let prior_skip = previous_key(&previous.skipped_hooks, path, &key)
            .and_then(|old| previous.skipped_hooks.get(old));
        let merged =
            merge_hooks_with_status(root, path, wanted, &before, prior_skip, Command::Confirm)?;
        if !merged.owned.is_empty() {
            after.hooks.insert(key.clone(), merged.owned);
        }
        if let Some(state) = merged.recovery {
            after.skipped_hooks.insert(key, state);
        }
        if merged.skipped.is_some() {
            skipped_hooks = merged.skipped;
        }
        items.push(merged.item);
    }
    Ok(skipped_hooks)
}

/// Record `fresh` entries over `entries`, replacing any entry for the same file under another
/// spelling, so one file keeps one authoritative record.
fn absorb<T>(entries: &mut BTreeMap<String, T>, fresh: BTreeMap<String, T>) {
    for (key, value) in fresh {
        let stale: Vec<String> = entries
            .keys()
            .filter(|old| **old != key && same_path(Path::new(old), Path::new(&key)))
            .cloned()
            .collect();
        for old in stale {
            entries.remove(&old);
        }
        entries.insert(key, value);
    }
}

/// Resolve the directories above `path` and keep the final component as written, so alternate
/// spellings of an ancestor (such as HOME) match while a leaf symlink stays a distinct path.
fn resolved(path: &Path) -> Option<PathBuf> {
    if !is_absolute_clean(path) {
        return None;
    }
    let name = path.file_name()?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())?;
    Some(scaffold::canonical(parent).ok()?.join(name))
}

pub(super) fn same_path(left: &Path, right: &Path) -> bool {
    matches!((resolved(left), resolved(right)), (Some(left), Some(right)) if left == right)
}

/// Match an existing receipt entry through alternate spellings of the same path.
pub(super) fn previous_key<'a, T>(
    entries: &'a BTreeMap<String, T>,
    path: &Path,
    key: &str,
) -> Option<&'a String> {
    if is_absolute_clean(Path::new(key))
        && let Some((old, _)) = entries.get_key_value(key)
    {
        return Some(old);
    }
    let wanted = resolved(path)?;
    entries
        .keys()
        .find(|old| resolved(Path::new(old)).is_some_and(|candidate| candidate == wanted))
}

pub(super) fn layout(roots: ProviderRoots, provider: HookProvider) -> Layout {
    match provider {
        HookProvider::Claude => {
            let hooks_root = roots.hooks_root.unwrap_or_else(|| roots.root.clone());
            let skill = roots.root.join("skills").join("formation");
            let hooks_path = hooks_root.join("settings.json");
            Layout {
                detect: roots.detect,
                root: roots.root,
                skill,
                plugin_root: None,
                hooks: Some((hooks_root, hooks_path)),
            }
        }
        HookProvider::Codex => {
            let hooks_root = roots.hooks_root.unwrap_or_else(|| roots.detect.clone());
            let skill = roots.root.join("formation");
            let hooks_path = hooks_root.join("hooks.json");
            Layout {
                detect: roots.detect,
                root: roots.root,
                skill,
                plugin_root: None,
                hooks: Some((hooks_root, hooks_path)),
            }
        }
        HookProvider::Antigravity => {
            let plugin = roots.root.join("config").join("plugins").join("formation");
            let skill = plugin.join("skills").join("formation");
            Layout {
                detect: roots.detect,
                root: roots.root,
                skill,
                plugin_root: Some(plugin),
                hooks: None,
            }
        }
    }
}

/// Merge Formation's groups into the hook document at `path`.
pub(super) fn merge_hooks(
    root: &Path,
    path: &Path,
    wanted: &Groups,
    before: &Groups,
    command: Command,
) -> Result<(Item, Groups), Error> {
    let outcome = merge_hooks_with_status(root, path, wanted, before, None, command)?;
    Ok((outcome.item, outcome.owned))
}

fn merge_hooks_with_status(
    root: &Path,
    path: &Path,
    wanted: &Groups,
    before: &Groups,
    prior_skip: Option<&SkippedHook>,
    command: Command,
) -> Result<HookMergeOutcome, Error> {
    let preserved = |detail: &str| Item {
        path: path.to_path_buf(),
        status: Status::Preserved,
        detail: Some(detail.to_owned()),
    };
    let skipped =
        |detail: &str, events: Vec<String>, hooks: Option<&serde_json::Map<String, Value>>| {
            HookMergeOutcome {
                item: preserved(detail),
                owned: before.clone(),
                skipped: Some(SkippedHooks {
                    path: path.to_path_buf(),
                    reason: detail.to_owned(),
                }),
                recovery: (!wanted.is_empty() && command != Command::Preview)
                    .then(|| merge_skipped(prior_skip, events, hooks, before)),
            }
        };
    let (current, mode) = match scaffold::inspect(path)? {
        Entry::Missing if wanted.is_empty() => {
            return Ok(HookMergeOutcome {
                item: preserved("hook file already absent"),
                owned: Groups::new(),
                skipped: None,
                recovery: None,
            });
        }
        Entry::Missing => (None, CONFIG_MODE),
        Entry::File { bytes, mode } => (Some(bytes), mode),
        Entry::Link => return Ok(skipped("a symbolic link", Vec::new(), None)),
        Entry::Dir | Entry::Other => return Ok(skipped("not a regular file", Vec::new(), None)),
    };
    let document = match &current {
        None => Value::Object(serde_json::Map::new()),
        Some(bytes) => match serde_json::from_slice(bytes) {
            Ok(value) => value,
            Err(_) => return Ok(skipped("not valid JSON", Vec::new(), None)),
        },
    };
    let original = document.clone();
    let empty = Groups::new();
    let previous = if current.is_some() { before } else { &empty };
    let recover = recovery_events(&document, wanted, previous, prior_skip);
    let merged = match hook::merge(document, wanted, previous, &recover) {
        Ok(merged) => merged,
        Err(error) => {
            let reason = error.reason();
            let hooks = original.get("hooks").and_then(Value::as_object);
            return Ok(skipped(reason, error.recovery_events(), hooks));
        }
    };
    let detail = (!merged.preserved.is_empty()).then(|| {
        format!(
            "kept your changes to the {} hooks",
            merged.preserved.join(", ")
        )
    });
    let status = if current.is_some() && merged.document == original {
        if merged.preserved.is_empty() {
            Status::Unchanged
        } else {
            Status::Preserved
        }
    } else if command == Command::Preview {
        Status::WouldUpdate
    } else {
        let mut bytes = serde_json::to_vec_pretty(&merged.document)
            .map_err(|source| Error::new(cw_base::Kind::Internal, "init_hooks", source))?;
        bytes.push(b'\n');
        if let Some(parent) = path.parent() {
            scaffold::ensure_dir(root, parent)?;
        }
        scaffold::write(path, &bytes, mode)?;
        if current.is_some() {
            Status::Updated
        } else {
            Status::Created
        }
    };
    Ok(HookMergeOutcome {
        item: Item {
            path: path.to_path_buf(),
            status,
            detail,
        },
        owned: merged.owned,
        skipped: None,
        recovery: None,
    })
}

/// Keep every unresolved skipped event and every observed opt-out across repeated unmergeable
/// runs until a merge succeeds.
fn merge_skipped(
    prior_skip: Option<&SkippedHook>,
    current_events: Vec<String>,
    hooks: Option<&serde_json::Map<String, Value>>,
    before: &Groups,
) -> SkippedHook {
    let mut opted_out: BTreeSet<String> = prior_skip
        .into_iter()
        .flat_map(|prior| prior.opted_out.iter().cloned())
        .collect();
    let mut events: BTreeSet<String> = prior_skip
        .into_iter()
        .flat_map(|prior| prior.events.iter().cloned())
        .filter(|event| !opted_out.contains(event))
        .collect();
    for event in current_events {
        if !opted_out.contains(&event) {
            events.insert(event);
        }
    }
    if let Some(hooks) = hooks {
        for (event, groups) in before {
            if events.contains(event) || opted_out.contains(event) {
                continue;
            }
            let intact = hooks
                .get(event)
                .and_then(Value::as_array)
                .is_some_and(|list| groups.iter().all(|group| list.contains(group)));
            if !intact {
                opted_out.insert(event.clone());
            }
        }
    }
    SkippedHook {
        events: events.into_iter().collect(),
        opted_out: opted_out.into_iter().collect(),
    }
}

/// Which events may be reinstalled after an earlier `init` preserved an unmergeable hook file.
///
/// Retaining `before` in `init.json` keeps ownership of healthy sibling events and preserves
/// intentional opt-outs across in-place repairs, while still letting a repaired event or a clean
/// replacement file without Formation's hook keys (including `{}`, `{"hooks": {}}`, or a document
/// containing only unrelated user hook events) reinstall every non-opted-out hook.
fn recovery_events(
    document: &Value,
    wanted: &Groups,
    before: &Groups,
    prior_skip: Option<&SkippedHook>,
) -> BTreeSet<String> {
    let Some(skipped) = prior_skip else {
        return BTreeSet::new();
    };
    if wanted.is_empty() {
        return BTreeSet::new();
    }
    let hooks = document.get("hooks").and_then(Value::as_object);
    let whole_file_replacement =
        hooks.is_none_or(|map| before.keys().all(|event| !map.contains_key(event)));
    let mut recover: BTreeSet<String> = if whole_file_replacement {
        wanted.keys().cloned().collect()
    } else {
        skipped.events.iter().cloned().collect()
    };
    for event in &skipped.opted_out {
        recover.remove(event);
    }
    recover
}

/// How detected registry state makes `init` skip a provider, if it does.
///
/// The registries (and Claude's `settings.json` when checking `enabledPlugins`) are read with
/// [`scaffold::peek`]: `init` never writes the registries, and the provider creates them under its
/// own umask, so a group-writable one is still read rather than refused.
pub(super) fn plugin_installed(
    layout: &Layout,
    provider: HookProvider,
    owned: bool,
) -> Result<Option<String>, Error> {
    match provider {
        HookProvider::Claude => {
            let path = layout.detect.join("plugins").join("installed_plugins.json");
            let Entry::File { bytes, .. } = scaffold::peek(&path)? else {
                return Ok(None);
            };
            let candidates = claude_user_plugins(&bytes);
            if candidates.is_empty() {
                return Ok(None);
            }
            let disabled = claude_disabled_plugins(&layout.detect.join("settings.json"))?;
            let id = candidates.into_iter().find(|id| !disabled.contains(id));
            Ok(id.map(|id| plugin_reason(&id, "claude plugin uninstall", &path)))
        }
        HookProvider::Codex => {
            let path = layout.detect.join("config.toml");
            let Entry::File { bytes, .. } = scaffold::peek(&path)? else {
                return Ok(None);
            };
            let id = codex_enabled_plugin(&bytes);
            Ok(id.map(|id| plugin_reason(&id, "codex plugin remove", &path)))
        }
        HookProvider::Antigravity => {
            let Some(plugin) = &layout.plugin_root else {
                return Ok(None);
            };
            if owned || scaffold::peek(plugin)? == Entry::Missing {
                return Ok(None);
            }
            Ok(Some(String::from(
                "an entry exists at the Antigravity plugin path; this marker does not verify that the plugin's hooks or skill are present or loaded by the client. Remove it with `agy plugin uninstall formation` to let formation init manage Antigravity",
            )))
        }
    }
}

/// User-scoped `formation@…` plugin IDs listed in Claude Code's `installed_plugins.json`.
///
/// Empty entry arrays, non-array values, malformed entries and non-user scopes (`project`,
/// `local`) do not qualify as user-scope plugin entries under `~/.claude`.
fn claude_user_plugins(bytes: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    let Some(plugins) = value.get("plugins").and_then(Value::as_object) else {
        return Vec::new();
    };
    plugins
        .iter()
        .filter(|(key, entries)| {
            key.starts_with(PLUGIN_PREFIX)
                && entries.as_array().is_some_and(|list| {
                    list.iter()
                        .any(|entry| entry.get("scope").and_then(Value::as_str) == Some("user"))
                })
        })
        .map(|(key, _)| key.clone())
        .collect()
}

/// Plugin IDs explicitly set to `false` under `enabledPlugins` in Claude Code's `settings.json`.
fn claude_disabled_plugins(path: &Path) -> Result<BTreeSet<String>, Error> {
    let Entry::File { bytes, .. } = scaffold::peek(path)? else {
        return Ok(BTreeSet::new());
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(BTreeSet::new());
    };
    let Some(enabled) = value.get("enabledPlugins").and_then(Value::as_object) else {
        return Ok(BTreeSet::new());
    };
    Ok(enabled
        .iter()
        .filter(|(key, flag)| key.starts_with(PLUGIN_PREFIX) && flag.as_bool() == Some(false))
        .map(|(key, _)| key.clone())
        .collect())
}

/// First enabled `formation@…` plugin table in Codex's `config.toml`.
///
/// Parses the file as TOML so equivalent key spellings (`"..."`, `'...'`, inline tables) match
/// uniformly. An omitted `enabled` key or `enabled = true` counts as enabled, while
/// `enabled = false` or an invalid non-boolean `enabled` value does not block `init`.
fn codex_enabled_plugin(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let value: toml::Value = toml::from_str(text).ok()?;
    let plugins = value.get("plugins")?.as_table()?;
    plugins.iter().find_map(|(key, entry)| {
        if !key.starts_with(PLUGIN_PREFIX) {
            return None;
        }
        let table = entry.as_table()?;
        let active = match table.get("enabled") {
            None => true,
            Some(flag) => flag.as_bool() == Some(true),
        };
        active.then(|| key.clone())
    })
}

/// Why a qualifying plugin entry's `id`, read from `registry`, makes `init` skip a provider.
///
/// Only an ID in the providers' own form is named, and only then with a removal command.
fn plugin_reason(id: &str, remove: &str, registry: &Path) -> String {
    if !valid_plugin_id(id) {
        return format!(
            "a formation plugin entry was detected, but its ID is invalid; this detection does not \
             verify that the client's hooks or skill are present or loaded. Correct or remove the \
             entry in {} to let formation init manage this provider",
            registry.display()
        );
    }
    format!(
        "the {id} plugin entry makes this provider plugin-managed; `formation init` does not \
         verify that the client has loaded its hooks or skill. Uninstall it (`{remove} {id}`) to \
         let formation init manage this provider"
    )
}

/// Whether all of `id` is `formation@<marketplace>`, with the ASCII letters, digits, `.`, `_`
/// and `-` that Claude Code and Codex accept in a marketplace name.
fn valid_plugin_id(id: &str) -> bool {
    id.strip_prefix(PLUGIN_PREFIX).is_some_and(|marketplace| {
        !marketplace.is_empty()
            && marketplace
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    })
}

fn embedded(provider: HookProvider, payload: &Payload<'_>) -> Result<Option<Groups>, Error> {
    let text = match provider {
        HookProvider::Claude => payload.claude_hooks,
        HookProvider::Codex => payload.codex_hooks,
        HookProvider::Antigravity => return Ok(None),
    };
    hook::embedded(text).map(Some).ok_or_else(|| {
        Error::new(
            cw_base::Kind::Internal,
            "init_payload",
            std::io::Error::other("the embedded hook file is not a hooks document"),
        )
    })
}
