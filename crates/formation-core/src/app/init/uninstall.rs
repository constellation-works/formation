//! Undo the current profile's recorded integrations without opening a group or its database.

use cw_base::Error;
use formation_store::scaffold::{self, Entry};
use std::path::{Path, PathBuf};

use super::hook::Groups;
use super::provider::{self, Layout};
use super::receipt::{Owned, Receipt};
use super::{HookProvider, Item, Status, file};
use crate::Env;
use crate::composition::{self, InitEnv};
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

const LEGACY_RELATIVE_DETAIL: &str =
    "recorded with a relative path by an older release; remove this path by hand";

/// Whether to apply the cleanup.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Read only, without taking the writer lock.
    Preview,
    /// Inspect again under the init lock and apply.
    Confirm,
}

/// The changes made or proposed, including paths left for the operator.
#[derive(serde::Serialize)]
pub struct Report {
    /// Whether this was a dry run.
    pub preview: bool,
    /// Whether anything was written or removed.
    pub changed: bool,
    /// Individual file outcomes.
    pub items: Vec<Item>,
    /// What remains to do.
    pub next: Vec<String>,
}

struct Uninstall;

impl App for Uninstall {
    type Command = Command;

    type Outcome = Report;

    fn room_access(_: &Command) -> RoomAccess<'_> {
        RoomAccess::None
    }

    fn audit(_: &Command) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, command: Command) -> Result<Report, Error> {
        let roots = composition::init_roots(ctx.env)?;
        uninstall(&roots, command)
    }
}

/// Preview or remove unchanged client files and hook registrations owned by init.
pub fn exec<R>(env: &Env, command: Command, finish: impl FnOnce(Result<Report, Error>) -> R) -> R {
    runtime::exec::<Uninstall, R>(env, command, finish)
}

fn uninstall(roots: &InitEnv, command: Command) -> Result<Report, Error> {
    let formation = roots.formation();
    let home = if scaffold::inspect(formation)? == Entry::Link {
        scaffold::canonical(formation)?
    } else {
        formation.to_path_buf()
    };
    let path = home.join("init.json");
    let preview = command == Command::Preview;
    let mut items = Vec::new();
    let mut next = Vec::new();
    // Validate the home and receipt before taking a lock. A missing receipt
    // is a no-op even on a machine where init has never run.
    let mut recorded = Receipt::load_owned(&path)?;
    let _lock = if !preview && recorded.is_some() {
        let lock = scaffold::lock(&home.join("init.lock"))?;
        recorded = Receipt::load_owned(&path)?;
        Some(lock)
    } else {
        None
    };
    let Some(mut receipt) = recorded else {
        return Ok(Report {
            preview,
            changed: false,
            items: vec![Item {
                path,
                status: Status::Preserved,
                detail: Some("no init receipt found".into()),
            }],
            next: vec![
                "Client files were left alone. Check the Formation home used for init.".into(),
            ],
        });
    };
    let before = receipt.providers.clone();
    let result = retire(roots, command, &mut receipt, &mut items);
    let update = receipt.providers != before;
    if update {
        if !preview
            && let Err(save) = receipt
                .encode()
                .and_then(|bytes| scaffold::write(&path, &bytes, 0o600))
        {
            return Err(match result {
                Ok(()) => save,
                Err(error) => super::unsaved(
                    &error,
                    &path,
                    &save,
                    ". Fix both errors and rerun formation uninstall --confirm.",
                ),
            });
        }
        items.push(Item {
            path,
            status: if preview {
                Status::WouldUpdate
            } else {
                Status::Updated
            },
            detail: Some("release the processed entries in the init receipt".into()),
        });
    }
    result?;
    if before.is_empty() {
        next.push("No recorded integrations to remove. Client files were left alone.".into());
    } else if preview && update {
        next.push("Run formation uninstall --confirm to apply these changes.".into());
    }
    if !receipt.providers.is_empty() {
        if items.iter().any(|item| {
            item.detail
                .as_deref()
                .is_some_and(|detail| detail.starts_with(LEGACY_RELATIVE_DETAIL))
        }) {
            next.push(
                "Entries recorded with a relative path by an older release cannot be matched \
                 automatically; remove those files and hook entries by hand."
                    .into(),
            );
        }
        next.push(
            "Check preserved paths and rerun with the original client profiles before removing \
             the CLI."
                .into(),
        );
    }
    next.push(
        "Duties, groups and mail stay in the Formation home. Remove the CLI separately.".into(),
    );
    Ok(Report {
        preview,
        changed: !preview && update,
        items,
        next,
    })
}

fn retire(
    roots: &InitEnv,
    command: Command,
    receipt: &mut Receipt,
    items: &mut Vec<Item>,
) -> Result<(), Error> {
    for provider in [
        HookProvider::Claude,
        HookProvider::Codex,
        HookProvider::Antigravity,
    ] {
        let name = provider.as_str();
        let Some(owned) = receipt.providers.get_mut(name) else {
            continue;
        };
        let layout = provider::layout(roots.resolve_provider(provider)?, provider);
        if provider == HookProvider::Codex
            && let Some(agents) = layout.root.parent()
        {
            let base = layout.plugin_root.as_deref().unwrap_or(&layout.skill);
            let has_local = owned
                .files
                .keys()
                .any(|key| local_file(base, Path::new(key)).is_some());
            if has_local && let Some(error) = provider::dir_refusal(agents, &layout.root) {
                return Err(error);
            }
        }
        retire_files(&layout, command, owned, items)?;
        let exact_hook = layout.hooks.as_ref().map(|(_, path)| file::key(path));
        let active = exact_hook
            .as_ref()
            .filter(|key| owned.hooks.contains_key(*key))
            .cloned();
        for key in owned
            .hooks
            .keys()
            .filter(|key| Some(*key) != active.as_ref())
        {
            items.push(preserved_hook(
                key,
                layout.hooks.as_ref().map(|(_, path)| path.as_path()),
            ));
        }
        if let (Some((root, path)), Some(key)) = (&layout.hooks, active) {
            if let Some(error) = provider::dir_refusal(root, root) {
                return Err(error);
            }
            let (mut item, remaining) =
                provider::merge_hooks(root, path, &Groups::new(), &owned.hooks[&key], command)?;
            if remaining.is_empty() {
                owned.hooks.remove(&key);
                owned.skipped_hooks.remove(&key);
            }
            if matches!(item.status, Status::WouldUpdate | Status::Updated) && item.detail.is_none()
            {
                item.detail = Some("remove recorded hook groups".into());
            }
            items.push(item);
        } else if let Some(key) = &exact_hook {
            owned.skipped_hooks.remove(key);
        }
        if owned.files.is_empty() && owned.hooks.is_empty() && owned.skipped_hooks.is_empty() {
            receipt.providers.remove(name);
        }
    }
    Ok(())
}

fn retire_files(
    layout: &Layout,
    command: Command,
    owned: &mut Owned,
    items: &mut Vec<Item>,
) -> Result<(), Error> {
    let base = layout.plugin_root.as_deref().unwrap_or(&layout.skill);
    let mut processed = Vec::new();
    for (key, digest) in &owned.files {
        let Some(path) = local_file(base, Path::new(key)) else {
            items.push(preserved_file(base, key));
            continue;
        };
        if let Some(parent) = path.parent()
            && let Some(error) = provider::dir_refusal(&layout.root, parent)
        {
            return Err(error);
        }
        if let Some(item) = file::retire(&path, digest, command)? {
            items.push(item);
        } else if command == Command::Confirm
            && let Some(parent) = path.parent()
        {
            // The file may already be gone, leaving an empty references directory.
            scaffold::remove_empty_dir(parent)?;
        }
        processed.push(key.clone());
    }
    // Keep the keys until cleanup succeeds so a retry can finish removing the
    // empty plugin directory even if all its files were removed on the first pass.
    if command == Command::Confirm && !processed.is_empty() {
        if let Some(error) = provider::dir_refusal(&layout.root, &layout.skill) {
            return Err(error);
        }
        scaffold::remove_empty_dir(&layout.skill)?;
        if let Some(plugin) = &layout.plugin_root {
            scaffold::remove_empty_dir(&plugin.join("skills"))?;
            scaffold::remove_empty_dir(plugin)?;
        }
    }
    for key in processed {
        owned.files.remove(&key);
    }
    Ok(())
}

fn outside(key: &str) -> Item {
    Item {
        path: PathBuf::from(key),
        status: Status::Preserved,
        detail: Some("outside the current installation".into()),
    }
}

fn legacy_relative(key: &str) -> Item {
    Item {
        path: PathBuf::from(key),
        status: Status::Preserved,
        detail: Some(LEGACY_RELATIVE_DETAIL.into()),
    }
}

fn resolved_mismatch(key: &str, target: &Path) -> Item {
    Item {
        path: PathBuf::from(key),
        status: Status::Preserved,
        detail: Some(format!(
            "recorded path resolves to {}; if this is the profile you installed, run \
             `formation init` with it first",
            target.display()
        )),
    }
}

fn preserved_file(base: &Path, key: &str) -> Item {
    let recorded = Path::new(key);
    if !recorded.is_absolute() {
        return legacy_relative(key);
    }
    if provider::is_absolute_clean(recorded)
        && let Some(parent) = recorded.parent()
        && let Some(anchor) = parent
            .ancestors()
            .find(|dir| provider::same_path(dir, base))
        && let Ok(relative) = recorded.strip_prefix(anchor)
    {
        return resolved_mismatch(key, &base.join(relative));
    }
    outside(key)
}

fn preserved_hook(key: &str, current: Option<&Path>) -> Item {
    let recorded = Path::new(key);
    if !recorded.is_absolute() {
        return legacy_relative(key);
    }
    if let Some(current) = current
        && provider::is_absolute_clean(recorded)
        && provider::same_path(recorded, current)
    {
        return resolved_mismatch(key, current);
    }
    outside(key)
}

/// Accept a recorded file path only when it is literally under the current verified physical root.
/// Re-resolving a mismatched recorded path through today's symlinks can lead into another profile.
fn local_file(base: &Path, recorded: &Path) -> Option<PathBuf> {
    if !provider::is_absolute_clean(recorded) {
        return None;
    }
    let parent = recorded.parent()?;
    parent.starts_with(base).then(|| recorded.to_path_buf())
}
