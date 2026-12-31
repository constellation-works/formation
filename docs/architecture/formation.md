---
type: architecture
summary: CLI argument parsing, command dispatch, host process ports and output rendering in formation.
reader: a contributor adding or changing a CLI command, subprocess adapter or output renderer
question: what does the formation binary crate own, how are its modules arranged, and where does execution enter?
created_date: 2026-12-08
updated_date: 2026-12-31
---

# formation

`formation` is the CLI surface crate: it declares the root parser in `cli.rs`, declares and translates subcommands and supervises host subprocesses in `command/`, renders command results in `output/`, and enters through `main`, `formation::run` and `command::dispatch`.

## What it owns

`formation` owns CLI composition, dispatch and output and may import `formation-core`, `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `tempfile`, `time`, `tracing-subscriber`, `unicode-width` and (on Unix) `libc`.

The crate defines the `clap` command grammar, adapts **host ports** (supervised subprocesses for watch probes, Codex wake queues, Scribe seat lookup, Codex hook trust checks and release updates), and owns stdout, stderr, terminal probing and human or JSON rendering. See the [Formation overview](../design/0-formation/1_overview.md), [terminal-output](../design/terminal-output/1_overview.md), [setup](../design/setup/1_overview.md) and [usage guide](../usage.md) for intent.

## Main modules

| Unit | Ownership and allowed imports |
| --- | --- |
| `cli.rs` | Owns the root command declaration and may import `command`, `clap` and `cw-cli`. |
| `command/` | Owns translation of CLI arguments into Formation app commands and may import `formation-core`, `output`, `clap`, `serde_json`, `tempfile` and (on Unix) `libc`. |
| `output/` | Owns command-result rendering and diagnostics and may import `formation-core`, `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `time`, `tracing-subscriber` and `unicode-width`. |

```
cli.rs
command/
output/
```

### Root parser

`cli.rs` declares the root `Cli` parser struct and wraps `command::Command`.

### Command handlers and host adapters

`command/` defines the `Command` enum, `dispatch` routing, sixteen subcommand variants (`unit` routed through `command/roster/`) and the shared host adapters under `command/common/`.

| Subcommand | Role |
| --- | --- |
| `duty` | Validate and read the Formation home's duty file by scope and phase (`check`, `list`, `show`), inspect group assignments (`--assigned`) and record evidence (`report`, `verify`, `block`, `waive`, `handoff`) |
| `grant` | Add, withhold, revoke, list and check **grants** (permissions delegated by the operator) |
| `group` | `command/group.rs` calls `app::group::exec` for open, read, change, staff, handoff and close. `output/group.rs` renders group views, staffing and close receipts |
| `hook` | Deliver unread mail through client **hooks** (Claude Code, Codex or Antigravity callbacks) |
| `house` | Validate and load the house catalog of grants, classes, subjects and rules |
| `init` | Install the embedded Formation skill and provider hooks |
| `mail` | Join or leave a group's mailbox, check presence, send, read, log and acknowledge mail |
| `rank` | `command/rank.rs` calls `app::rank::exec` once for list or show. `output/rank.rs` renders the shared catalog definitions |
| `request` | Open, advise, pass, settle, reopen, carry and list decision requests |
| `roster` | Add, show, list, update and retire a group's seats |
| `rule` | List and inspect standing rules in a group |
| `status` | Show a read-only overview of a group |
| `unit` | Add, move, update and retire deployed units; list and show platoon-command **unit** kind definitions from the shared catalog, or deployed units with `list --deployed` |
| `uninstall` | Preview or remove unchanged skills and hooks through `command/init.rs` |
| `update` | Install a published release and refresh the skill and hooks |
| `watch` | Manage timed probes and wait for new probe results |

Shared host adapters in `command/common/`:

| Adapter | Role |
| --- | --- |
| `codex_hook.rs` | Queries the local Codex app server for hook trust via the supervised exchange port |
| `codex_wake.rs` | Queues the fixed wake line for an idle Codex session using an allowlisted child environment |
| `host.rs` | Runs host adapter requests (planned seat starts and the close fence) through the supervised subprocess boundary with a cleared environment |
| `probe.rs` | Supervises every child process (watch probes, Codex wake and hook trust checks, Scribe lookup, host adapter requests, release updates) with timeouts, output caps and signal handling |
| `stdin.rs` | Reads bounded standard input for commands that accept a document |

### Output rendering

`output/` owns Formation command-result rendering: JSON payloads, human tables and application diagnostics. Helpers in `output/common/` resolve the output mode (`--json`, `FORMATION_FORMAT` or terminal attachment), configure `tracing-subscriber` on stderr, map core errors to diagnostics and exit codes, and read width and colour from `cw-cli` and `cw-app`. Clap handles help and version through its parser exit path; `formation::run` routes hook parse errors to `output::hook_usage` and other parser errors through `output::clap_usage_error`, which gives clap's rendered lines to the cw-cli sink so control characters they repeat are escaped. After parsing, Formation renders application usage diagnostics through the command's output module; for example, `formation update --version bogus --json` writes a structured `update_version` diagnostic to stderr and exits 2 through `output::update::write`.

Per-command modules render tables and JSON payloads for each subject.

## Dependencies

| Kind | Crates |
| --- | --- |
| Workspace (production) | `formation-core` (`formation-store` is a dev-dependency for tests only; see [ARCHITECTURE.md](../../ARCHITECTURE.md)) |
| Shared kit | `cw-app`, `cw-cli` (`cw-testkit` in dev-dependencies only) |
| External (production) | `clap`, `serde`, `serde_json`, `tempfile`, `time`, `tracing-subscriber`, `unicode-width`, and on Unix `libc` |
| External (dev-only) | `sha2`, `syn`, `proc-macro2` |

### Internal boundaries

[The Rust dependency test](../../crates/formation/tests/dependency_direction.rs) checks that output never imports the parser or command handlers. [The shell script](../../scripts/check-dependency-direction.sh) checks crate edges, layout and forbidden names in handlers. Clippy and [the terminal guard](../../scripts/check-terminal-guard.sh) check stream, environment and process ownership.

| Boundary | Rule |
| --- | --- |
| `command/` | Translates arguments and runs host ports without opening a `Store`, `Runtime` or `Ctx` |
| `output/` | Sole layer allowed to write stdout or stderr for command results, probe terminal attachment, read `FORMATION_FORMAT` or install the log subscriber; never imports `cli.rs` or `command/` |
| Child processes | Only `command/common/probe.rs` may spawn a child process in production code |

## Entry points

| Entry point | File | Role |
| --- | --- | --- |
| `main` | `main.rs` | Captures `formation_core::Env::from_process()` and returns the `ExitCode` from `formation::run` |
| `formation::run` | `lib.rs` | Parses `cli::Cli`, routes `hook` usage errors, starts logging for non-hook commands, attaches terminal status, snapshots wake, update and host adapter child environments and `current_exe`, and calls `command::dispatch` |
| `command::dispatch` | `command/mod.rs` | Routes each `Command` variant to its `command::*` handler |
