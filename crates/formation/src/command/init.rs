//! Scaffold the embedded Formation skill and provider hooks.

use clap::{Args, ValueEnum};
use formation_core::Env;
use formation_core::app::init::{self, Command, HookProvider, Payload};
use std::process::ExitCode;

use crate::output;

/// Embed each skill file at its path relative to `plugin/skills/formation`.
macro_rules! skill_files {
    ($($path:literal),+ $(,)?) => {
        &[$(($path, include_bytes!(concat!("../../../../plugin/skills/formation/", $path)))),+]
    };
}

/// The skill, in write order: `SKILL.md` last, after every file it links to.
/// `tests/init.rs` checks the installed skill against the plugin directory.
const SKILL: &[(&str, &[u8])] = skill_files![
    "assets/orbit-mcp.json",
    "assets/seat-card.md",
    "assets/units.yaml",
    "evals/cases.md",
    "references/authority.md",
    "references/close-out.md",
    "references/continuity.md",
    "references/mail.md",
    "references/platoon-command.md",
    "references/proactive.md",
    "references/provider-antigravity.md",
    "references/provider-claude.md",
    "references/provider-codex.md",
    "references/records.md",
    "references/role-advisor.md",
    "references/role-aide.md",
    "references/role-captain.md",
    "references/role-chief.md",
    "references/role-lieutenant.md",
    "references/role-sentry.md",
    "references/role-sergeant.md",
    "references/role-specialist.md",
    "references/roster.md",
    "references/run.md",
    "references/start.md",
    "references/units.md",
    "scripts/attention-read.sh",
    "scripts/ci-read.sh",
    "scripts/record-check.sh",
    "SKILL.md",
];

/// Install the Formation skill and hooks for Claude Code, Codex and Antigravity.
#[derive(Args)]
#[command(after_help = concat!(
    "Writes the skill and hooks embedded in this binary into each provider's user configuration ",
    "and creates the Formation home with an example duty.toml when none exists; an existing ",
    "duty.toml is never replaced. Without --provider it installs for every provider whose ",
    "configuration directory exists. A directory writable by group or other users is refused, not ",
    "treated as absent: it is reported as skipped with the reason, or the command fails with the ",
    "refusal when no provider can install. Rerunning updates what formation init wrote and preserves ",
    "your edits and unrelated settings. It never marks hooks trusted; a provider whose ",
    "Formation plugin is installed is skipped.\n\n",
    "Examples:\n  formation init\n  formation init --provider codex --json"
))]
pub(crate) struct Init {
    /// Provider to install for (repeatable; default: every provider found).
    #[arg(long, value_enum)]
    provider: Vec<Provider>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

impl Init {
    pub(crate) fn json(&self) -> bool {
        self.json
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Provider {
    Claude,
    Codex,
    Antigravity,
}

pub(crate) fn run(env: &Env, args: Init) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let providers = args
        .provider
        .iter()
        .map(|provider| match provider {
            Provider::Claude => HookProvider::Claude,
            Provider::Codex => HookProvider::Codex,
            Provider::Antigravity => HookProvider::Antigravity,
        })
        .collect();
    let command = Command {
        providers,
        payload: Payload {
            skill: SKILL,
            claude_hooks: include_str!("../../../../plugin/hooks/claude.json"),
            codex_hooks: include_str!("../../../../plugin/hooks/codex.json"),
            antigravity_hooks: include_bytes!("../../../../plugin/hooks.json"),
            antigravity_manifest: include_bytes!("../../../../plugin/plugin.json"),
        },
        version: env!("CARGO_PKG_VERSION"),
        duty_example: include_bytes!("../../../../examples/duty.toml"),
    };
    init::exec(env, command, |result| output::init(result, mode))
}
