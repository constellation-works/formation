//! The `init` app: `formation init`, which scaffolds the binary's embedded Formation skill and
//! provider hooks into each selected provider's user configuration and creates the Formation
//! home. `formation uninstall` uses the receipt to undo those client integrations.
//!
//! It is idempotent and preserves what it does not own. A receipt in the Formation home
//! (`init.json`) records a digest of every file it wrote and every hook group it added, so a
//! rerun updates only what still matches what it wrote, removes files a newer payload no
//! longer ships, and leaves every user edit, link and unrelated setting in place. It writes no
//! trust record: each provider reviews new hooks itself. A provider whose Formation plugin is
//! installed (`make update-plugins` or `agy plugin install`) is skipped, so the plugin and
//! `init` never install the same hooks twice.

mod file;
mod hook;
mod provider;
mod receipt;
#[cfg(test)]
mod tests;
pub mod uninstall;

use cw_base::{Error, Kind};
use formation_store::scaffold;
use std::path::{Component, Path, PathBuf};

use crate::Env;
use crate::composition::{self, InitEnv};
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};
use provider::{InstallOutcome, Layout, SkippedHooks};
use receipt::Receipt;

pub use formation_store::contract::HookProvider;

const INIT_RECOVERY: &str = ", so files written before this failure are not recorded as owned \
    and a rerun preserves them; fix the receipt path, then remove those files and rerun \
    formation init";

/// The plugin payload embedded in the executable.
pub struct Payload<'a> {
    /// The Formation skill: each file's path relative to the skill directory and its bytes.
    pub skill: &'a [(&'a str, &'a [u8])],
    /// The Claude Code hooks document (`plugin/hooks/claude.json`).
    pub claude_hooks: &'a str,
    /// The Codex hooks document (`plugin/hooks/codex.json`).
    pub codex_hooks: &'a str,
    /// The Antigravity plugin's hooks file (`plugin/hooks.json`).
    pub antigravity_hooks: &'a [u8],
    /// The Antigravity plugin manifest (`plugin/plugin.json`).
    pub antigravity_manifest: &'a [u8],
    /// The Antigravity plugin logo asset (`plugin/assets/logo.svg`).
    pub antigravity_logo: &'a [u8],
}

/// An `init` command.
pub struct Command<'a> {
    /// The providers to install for; empty selects every provider whose directory exists.
    pub providers: Vec<HookProvider>,
    /// The embedded payload.
    pub payload: Payload<'a>,
    /// The version of the running executable, recorded in the receipt.
    pub version: &'a str,
    /// The example `duty.toml`, written to the Formation home only when no file is there.
    pub duty_example: &'a [u8],
}

/// What happened to one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Written where nothing was.
    Created,
    /// Rewritten from an earlier `formation init`.
    Updated,
    /// Already as the payload has it.
    Unchanged,
    /// Preview of a whole file removal.
    WouldRemove,
    /// Preview of a hook or receipt update.
    WouldUpdate,
    /// Removed an unchanged file written by an earlier `formation init`.
    Removed,
    /// Left as it is: edited, unowned, a link or not a regular file.
    Preserved,
}

/// One path handled during setup or removal.
#[derive(Debug, serde::Serialize)]
pub struct Item {
    /// The absolute path.
    pub path: PathBuf,
    /// What happened to it.
    pub status: Status,
    /// Why it was preserved, or which hook events were.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Whether a provider was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    /// Its skill and hooks were reconciled.
    Installed,
    /// Left alone; `reason` says why.
    Skipped,
}

/// One provider's result.
#[derive(Debug, serde::Serialize)]
pub struct ProviderReport {
    /// The provider.
    pub provider: HookProvider,
    /// Whether it was installed.
    pub status: ProviderStatus,
    /// Why it was skipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The skill directory it was installed to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<PathBuf>,
    /// The paths handled, in write order.
    pub items: Vec<Item>,
}

/// Outcome of a bounded, non-executing filtered scan of the invoking `PATH` for `formation`.
///
/// This scan never runs the candidate and never invokes a client's own launcher lookup, so even
/// `Candidate` is unverified (`verified: false`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutableStatus {
    /// Found a candidate in a trusted absolute `PATH` directory outside shell-only user or
    /// package-manager locations, with no untrusted `PATH` entry preceding it (still unverified).
    Candidate,
    /// Found a candidate in a shell-only directory that desktop apps launched outside a shell may
    /// not inherit, with no untrusted `PATH` entry preceding it.
    ShellOnly,
    /// Found a trusted candidate, but an empty, relative, dot-segment, or world-writable `PATH`
    /// entry precedes it, so a launcher's unfiltered lookup may shadow it.
    UntrustedPath,
    /// No executable candidate was found in any trusted absolute directory on `PATH`.
    Missing,
}

/// Diagnostic for whether the invoking `PATH` exposes a trusted `formation` candidate for hooks.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct HookExecutable {
    /// Filtered `PATH` scan classification.
    pub status: ExecutableStatus,
    /// Candidate path found by the filtered `PATH` scan, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidate: Option<PathBuf>,
    /// Whether an empty, relative, dot-segment, or world-writable `PATH` entry preceded the
    /// candidate (or appeared on `PATH` when no trusted candidate matched).
    pub untrusted_preceding: bool,
    /// Always `false`: `init` does not execute candidates or inspect a client launcher's `PATH`.
    pub verified: bool,
}

/// What `formation init` did.
#[derive(Debug, serde::Serialize)]
pub struct Report {
    /// The Formation home and its layout.
    pub home: Vec<Item>,
    /// Each provider considered.
    pub providers: Vec<ProviderReport>,
    /// Whether any file or directory changed.
    pub changed: bool,
    /// Reachability of `formation` on the current `PATH` when hooks were installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hook_executable: Option<HookExecutable>,
    /// Steps left to the operator.
    pub next: Vec<String>,
}

/// What auto-detection made of one provider.
enum Choice {
    /// Named, or its directory exists, paired with its verified layout.
    Install(HookProvider, Layout),
    /// Its directory exists or its path is refused; the error names the path and why.
    Held(HookProvider, Error),
}

struct Init<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for Init<'a> {
    type Command = Command<'a>;

    type Outcome = Report;

    fn room_access<'c>(_: &'c Command<'a>) -> RoomAccess<'c> {
        RoomAccess::None
    }

    fn audit(_: &Command<'a>) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command<'a>) -> Result<Report, Error> {
        let roots = composition::init_roots(ctx.env)?;
        install_with(&roots, &cmd)
    }
}

/// The providers an earlier `formation init` installed, read from its receipt at `path`.
///
/// # Errors
/// A receipt that cannot be read or parsed.
pub fn installed_providers(path: &Path) -> Result<Vec<HookProvider>, Error> {
    let (receipt, _) = Receipt::load(path)?;
    Ok([
        HookProvider::Claude,
        HookProvider::Codex,
        HookProvider::Antigravity,
    ]
    .into_iter()
    .filter(|provider| receipt.providers.contains_key(provider.as_str()))
    .collect())
}

/// Scaffold the embedded skill and hooks for the selected providers.
pub fn exec<R>(env: &Env, cmd: Command<'_>, finish: impl FnOnce(Result<Report, Error>) -> R) -> R {
    runtime::exec::<Init<'_>, R>(env, cmd, finish)
}

#[cfg(test)]
fn install(roots: &composition::InitRoots, cmd: &Command<'_>) -> Result<Report, Error> {
    let env = InitEnv::fixed(composition::InitRoots {
        formation: roots.formation.clone(),
        claude: roots.claude.clone(),
        codex: roots.codex.clone(),
        agents_skills: roots.agents_skills.clone(),
        gemini: roots.gemini.clone(),
    });
    install_with(&env, cmd)
}

fn install_with(roots: &InitEnv, cmd: &Command<'_>) -> Result<Report, Error> {
    let selected = select(roots, &cmd.providers)?;
    let formation = roots.formation();
    let receipt_path = formation.join("init.json");
    let (preflight_receipt, _) = Receipt::load(&receipt_path)?;
    let mut choices = Vec::new();
    for choice in selected {
        match choice {
            Choice::Install(provider, layout) => {
                match provider::refusal(&layout, provider, &cmd.payload, &preflight_receipt)? {
                    Some(refusal) => choices.push(Choice::Held(provider, refusal)),
                    None => choices.push(Choice::Install(provider, layout)),
                }
            }
            held @ Choice::Held(..) => choices.push(held),
        }
    }
    // Named providers must all pass preflight before any home or provider writes.
    if !cmd.providers.is_empty()
        && choices
            .iter()
            .any(|choice| matches!(choice, Choice::Held(..)))
    {
        return Err(unselected(choices));
    }
    if choices
        .iter()
        .any(|choice| matches!(choice, Choice::Held(..)))
    {
        let mut can_install = false;
        for choice in &choices {
            if let Choice::Install(provider, layout) = choice {
                let owned = *provider == HookProvider::Antigravity
                    && preflight_receipt.providers.contains_key(provider.as_str());
                if provider::plugin_installed(layout, *provider, owned)?.is_none() {
                    can_install = true;
                    break;
                }
            }
        }
        if !can_install {
            return Err(unselected(choices));
        }
    }
    let mut home = Vec::new();
    home.push(directory(formation, formation)?);
    let _lock = scaffold::lock(&formation.join("init.lock"))?;
    home.push(duty_example(
        &formation.join(composition::DUTY_FILE),
        cmd.duty_example,
    )?);
    let (mut receipt, receipt_before) = Receipt::load(&receipt_path)?;
    let mut outcomes = Vec::new();
    for choice in choices {
        match choice {
            Choice::Install(provider, layout) => {
                match provider::install(&layout, provider, &cmd.payload, &mut receipt) {
                    Ok(outcome) => outcomes.push(outcome),
                    Err(error) => {
                        receipt.version = cmd.version.to_owned();
                        let saved = receipt
                            .encode()
                            .and_then(|bytes| scaffold::write(&receipt_path, &bytes, 0o600));
                        return Err(match saved {
                            Ok(()) => error,
                            Err(save) => unsaved(&error, &receipt_path, &save, INIT_RECOVERY),
                        });
                    }
                }
            }
            Choice::Held(provider, refusal) => outcomes.push(InstallOutcome {
                report: ProviderReport {
                    provider,
                    status: ProviderStatus::Skipped,
                    reason: Some(refusal.to_string()),
                    skill: None,
                    items: Vec::new(),
                },
                skipped_hooks: None,
            }),
        }
    }
    receipt.version = cmd.version.to_owned();
    let receipt_bytes = receipt.encode()?;
    let receipt_status = if receipt_before.as_deref() == Some(receipt_bytes.as_slice()) {
        Status::Unchanged
    } else {
        scaffold::write(&receipt_path, &receipt_bytes, 0o600)?;
        if receipt_before.is_some() {
            Status::Updated
        } else {
            Status::Created
        }
    };
    home.push(Item {
        path: receipt_path,
        status: receipt_status,
        detail: None,
    });
    let changed = home
        .iter()
        .chain(
            outcomes
                .iter()
                .flat_map(|outcome| outcome.report.items.iter()),
        )
        .any(|item| {
            matches!(
                item.status,
                Status::Created | Status::Updated | Status::Removed
            )
        });
    let any_installed = outcomes
        .iter()
        .any(|outcome| outcome.report.status == ProviderStatus::Installed);
    let hook_executable = any_installed.then(|| diagnose_hook_executable(roots));
    let next = next_steps(&outcomes, hook_executable.as_ref());
    let reports = outcomes.into_iter().map(|outcome| outcome.report).collect();
    Ok(Report {
        home,
        providers: reports,
        changed,
        hook_executable,
        next,
    })
}

/// The providers to install: those named, or every provider whose directory exists. Only a
/// missing directory is absent; a refused one is held back with its refusal, which is reported
/// as a skip beside the providers that install. When none can install, the refusal is the error.
fn select(roots: &InitEnv, named: &[HookProvider]) -> Result<Vec<Choice>, Error> {
    let all = [
        HookProvider::Claude,
        HookProvider::Codex,
        HookProvider::Antigravity,
    ];
    if !named.is_empty() {
        let mut choices = Vec::new();
        for provider in all.into_iter().filter(|provider| named.contains(provider)) {
            match roots.resolve_provider(provider) {
                Ok(resolved) => {
                    choices.push(Choice::Install(
                        provider,
                        provider::layout(resolved, provider),
                    ));
                }
                Err(refusal) => choices.push(Choice::Held(provider, refusal)),
            }
        }
        return Ok(choices);
    }
    let mut choices = Vec::new();
    for provider in all {
        let layout = match roots.resolve_provider(provider) {
            Ok(resolved) => provider::layout(resolved, provider),
            Err(refusal) => {
                choices.push(Choice::Held(provider, refusal));
                continue;
            }
        };
        match scaffold::inspect(&layout.detect) {
            Ok(scaffold::Entry::Missing) => {}
            Ok(_) => choices.push(Choice::Install(provider, layout)),
            Err(refusal) => choices.push(Choice::Held(provider, refusal)),
        }
    }
    if choices
        .iter()
        .any(|choice| matches!(choice, Choice::Held(..)))
    {
        let formation = roots.formation();
        let antigravity_owned = if choices
            .iter()
            .any(|choice| matches!(choice, Choice::Install(HookProvider::Antigravity, _)))
            && matches!(scaffold::inspect(formation)?, scaffold::Entry::Dir)
        {
            Receipt::load(&formation.join("init.json"))?
                .0
                .providers
                .contains_key(HookProvider::Antigravity.as_str())
        } else {
            false
        };
        let mut can_install = false;
        for choice in &choices {
            if let Choice::Install(provider, layout) = choice {
                let owned = *provider == HookProvider::Antigravity && antigravity_owned;
                if provider::plugin_installed(layout, *provider, owned)?.is_none() {
                    can_install = true;
                    break;
                }
            }
        }
        if !can_install {
            return Err(unselected(choices));
        }
    }
    if choices
        .iter()
        .any(|choice| matches!(choice, Choice::Install(..)))
    {
        return Ok(choices);
    }
    Err(unselected(choices))
}

/// Keep the provider's kind and code when saving partial progress also fails.
fn unsaved(error: &Error, receipt_path: &Path, save: &Error, recovery: &str) -> Error {
    Error::new(
        error.kind(),
        error.code(),
        std::io::Error::other(format!(
            "{error}; the receipt {} could not be saved ({save}){recovery}",
            receipt_path.display()
        )),
    )
}

/// The error when no provider can install: the refusals, each path named, or `no_provider` when
/// no provider directory exists at all.
fn unselected(choices: Vec<Choice>) -> Error {
    let mut refusals: Vec<Error> = choices
        .into_iter()
        .filter_map(|choice| match choice {
            Choice::Held(_, refusal) => Some(refusal),
            Choice::Install(..) => None,
        })
        .collect();
    if refusals.len() < 2 {
        return refusals.pop().unwrap_or_else(|| {
            Error::new(
                Kind::Refused,
                "no_provider",
                std::io::Error::other(
                    "no Claude Code, Codex or Antigravity configuration found; pass --provider",
                ),
            )
        });
    }
    let kind = refusals[0].kind();
    let code = refusals[0].code();
    let message = refusals
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    Error::new(kind, code, std::io::Error::other(message))
}

fn directory(root: &Path, path: &Path) -> Result<Item, Error> {
    let created = scaffold::ensure_dir(root, path)?;
    Ok(Item {
        path: path.to_path_buf(),
        status: if created {
            Status::Created
        } else {
            Status::Unchanged
        },
        detail: None,
    })
}

/// Create the example `duty.toml` only where nothing exists. An existing file, edited or not,
/// a link or anything else at the path is never replaced; it is only compared with the example.
fn duty_example(path: &Path, example: &[u8]) -> Result<Item, Error> {
    let status = if scaffold::create_file(path, example)? {
        Status::Created
    } else {
        match scaffold::peek(path) {
            Ok(scaffold::Entry::File { bytes, .. }) if bytes == example => Status::Unchanged,
            _ => Status::Preserved,
        }
    };
    Ok(Item {
        path: path.to_path_buf(),
        status,
        detail: None,
    })
}

fn diagnose_hook_executable(roots: &InitEnv) -> HookExecutable {
    let search = roots.find_trusted_program("formation");
    let Some(candidate) = search.candidate else {
        return HookExecutable {
            status: ExecutableStatus::Missing,
            candidate: None,
            untrusted_preceding: search.untrusted_preceding,
            verified: false,
        };
    };
    let status = if search.untrusted_preceding {
        ExecutableStatus::UntrustedPath
    } else if candidate
        .parent()
        .is_some_and(|dir| is_shell_only_dir(dir, roots.user_home()))
    {
        ExecutableStatus::ShellOnly
    } else {
        ExecutableStatus::Candidate
    };
    HookExecutable {
        status,
        candidate: Some(candidate),
        untrusted_preceding: search.untrusted_preceding,
        verified: false,
    }
}

/// Whether `dir` is a user-home or shell-configured package-manager directory that desktop GUI
/// apps launched outside an interactive shell (such as macOS Finder or Dock) may not inherit.
fn is_shell_only_dir(dir: &Path, user_home: &Path) -> bool {
    let canonical_dir = scaffold::canonical(dir).ok();
    if !user_home.as_os_str().is_empty() {
        if dir.starts_with(user_home) {
            return true;
        }
        if let (Some(resolved_dir), Ok(resolved_home)) =
            (canonical_dir.as_deref(), scaffold::canonical(user_home))
            && resolved_dir.starts_with(&resolved_home)
        {
            return true;
        }
    }
    is_shell_managed_prefix(dir)
        || canonical_dir
            .as_deref()
            .is_some_and(is_shell_managed_prefix)
}

fn is_shell_managed_prefix(dir: &Path) -> bool {
    const PREFIXES: &[&str] = &["/opt/homebrew", "/home/linuxbrew/.linuxbrew", "/opt/local"];
    if PREFIXES.iter().any(|prefix| dir.starts_with(prefix)) {
        return true;
    }
    let mut previous_local = false;
    for part in dir.components() {
        let Component::Normal(segment) = part else {
            previous_local = false;
            continue;
        };
        let Some(name) = segment.to_str() else {
            previous_local = false;
            continue;
        };
        if matches!(
            name,
            ".nvm"
                | ".fnm"
                | ".volta"
                | ".asdf"
                | ".mise"
                | ".nodenv"
                | ".cargo"
                | ".linuxbrew"
                | "homebrew"
        ) {
            return true;
        }
        if previous_local && name == "bin" {
            return true;
        }
        previous_local = name == ".local";
    }
    false
}

fn next_steps(
    outcomes: &[InstallOutcome],
    hook_executable: Option<&HookExecutable>,
) -> Vec<String> {
    let mut next = Vec::new();
    let outcome_for = |provider| {
        outcomes.iter().find(|outcome| {
            outcome.report.provider == provider
                && outcome.report.status == ProviderStatus::Installed
        })
    };
    if let Some(outcome) = outcome_for(HookProvider::Claude) {
        next.push(match &outcome.skipped_hooks {
            Some(SkippedHooks { path, reason }) => format!(
                "Claude Code: hooks were not installed because {} was preserved ({reason}). \
                 Repair or replace that file and rerun `formation init --provider claude`, then \
                 open a new chat.",
                path.display()
            ),
            None => String::from(
                "Claude Code: open a new chat so it loads the Formation hooks; review them with /hooks.",
            ),
        });
    }
    if let Some(outcome) = outcome_for(HookProvider::Codex) {
        next.push(match &outcome.skipped_hooks {
            Some(SkippedHooks { path, reason }) => format!(
                "Codex: hooks were not installed because {} was preserved ({reason}). Repair or \
                 replace that file and rerun `formation init --provider codex`, then open a new \
                 chat and trust the hooks in /hooks (CLI) or Settings > Hooks.",
                path.display()
            ),
            None => String::from(
                "Codex: open a new chat, then review and trust the Formation hooks in /hooks (CLI) or Settings > Hooks; Codex runs no new hook until you trust it.",
            ),
        });
    }
    if let Some(outcome) = outcome_for(HookProvider::Antigravity) {
        next.push(match &outcome.skipped_hooks {
            Some(SkippedHooks { path, reason }) => format!(
                "Antigravity: hooks were not installed or updated because {} was preserved \
                 ({reason}). Verify, repair, or replace that file and rerun `formation init \
                 --provider antigravity`, then open a new conversation.",
                path.display()
            ),
            None => String::from(
                "Antigravity: open a new conversation so it loads the Formation plugin.",
            ),
        });
    }
    if let Some(executable) = hook_executable {
        match executable.status {
            ExecutableStatus::Missing => {
                let extra = if executable.untrusted_preceding {
                    " Untrusted PATH entries (empty, relative, dot-segment, or world-writable) \
                     were skipped and not trusted."
                } else {
                    ""
                };
                next.push(format!(
                    "Warning: no trusted `formation` candidate was found on PATH.{extra} \
                     Installed hooks call `formation` by name and exit 0 without delivering mail \
                     when it is missing. Add a trusted directory holding `formation` to PATH and \
                     ensure desktop apps inherit it (macOS apps launched from Finder or Dock do \
                     not read shell startup files), then open a new chat."
                ));
            }
            ExecutableStatus::UntrustedPath => {
                let found = executable
                    .candidate
                    .as_deref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                next.push(format!(
                    "Warning: filtered PATH scan found candidate {found}, but an earlier \
                     untrusted PATH entry (empty, relative, dot-segment, or world-writable) \
                     precedes it. Shipped hooks use the launcher's unfiltered lookup, which may \
                     shadow that candidate or differ in desktop apps. Remove untrusted PATH \
                     entries, keep `formation` in a trusted directory inherited by your client, \
                     and verify delivery in a new chat."
                ));
            }
            ExecutableStatus::ShellOnly => {
                let found = executable
                    .candidate
                    .as_deref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                next.push(format!(
                    "Warning: filtered PATH scan found candidate {found} (not executed; launcher \
                     lookup unverified), which is in a shell-only directory that desktop apps \
                     launched outside your shell (such as from macOS Finder or Dock) may not \
                     inherit. Launch the client from a shell with that PATH or expose `formation` \
                     on the desktop PATH (for example via /usr/local/bin or launchd user PATH), \
                     then open a new chat."
                ));
            }
            ExecutableStatus::Candidate => {
                let found = executable
                    .candidate
                    .as_deref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                next.push(format!(
                    "Keep `formation` on PATH (filtered scan found candidate {found}; not \
                     executed, and the client launcher's own lookup and desktop PATH are \
                     unverified here): hooks call `formation` by name and exit 0 without \
                     delivering mail when it is missing."
                ));
            }
        }
    }
    next
}
