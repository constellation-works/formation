---
type: architecture
summary: CLI argument parsing, command dispatch, host process ports and output rendering in formation.
created_date: 2026-12-08
updated_date: 2026-12-10
---

# formation

## What it owns

`formation` owns CLI composition, dispatch and output and may import `formation-core`, `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `time`, `tracing-subscriber`, `unicode-width` and (on Unix) `libc`.

It declares the clap command grammar, adapts host subprocesses (probes, Codex wake queue, release updates), and owns all stdout, stderr, terminal probing, and JSON/table rendering. See the [Formation overview](../design/0-formation/1_overview.md), [terminal-output](../design/terminal-output/1_overview.md), [setup](../design/setup/1_overview.md), and [usage guide](../usage.md) for intent.

## Main modules

| Unit | Ownership and allowed imports |
| --- | --- |
| `cli.rs` | Owns the root command declaration and may import `command`, `clap` and `cw-cli`. |
| `command/` | Owns translation of CLI arguments into Formation app commands and may import `formation-core`, `output`, `clap`, `serde_json` and (on Unix) `libc`. |
| `output/` | Owns Formation stdout, stderr and diagnostic rendering and may import `formation-core`, `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `time`, `tracing-subscriber` and `unicode-width`. |

```
cli.rs
command/
output/
```

- `cli.rs`: Root `Cli` parser declaration wrapping `command::Command`.
- `command/`: The `Command` enum, `dispatch` routing to each handler, and subcommand argument structs and handlers (`card`, `grant`, `hook`, `house`, `init`, `mail`, `request`, `roster`, `rule`, `status`, `update`, `watch`) plus `common/` host adapters (`codex_wake.rs`, `probe.rs`, `stdin.rs`).
- `output/`: Terminal/JSON mode resolution, logging subscriber setup, diagnostic mapping, and per-command table and payload renderers, including the seat card in `card.rs`.

## Dependencies

- **Workspace crates:** `formation-core` in production (`formation-store` is a dev-dependency only for tests; see [ARCHITECTURE.md](../../ARCHITECTURE.md)).
- **Shared kit:** `cw-app`, `cw-cli` (`cw-testkit` in dev-dependencies only).
- **External crates:** `clap`, `serde`, `serde_json`, `time`, `tracing-subscriber`, `unicode-width`, and on Unix `libc` (plus `sha2`, `syn`, `proc-macro2`, and `tempfile` in dev-dependencies).
- **Internal boundaries:** enforced by [the dependency gate](../../scripts/check-dependency-direction.sh) and `clippy.toml` — `command/` translates arguments and runs host ports without opening a `Store` or `Runtime`; `output/` is the sole layer permitted to write stdout/stderr, probe terminal attachment, read output-format variables, or install the log subscriber, and it never imports `cli.rs` or `command/`.

## Entry points

- `main` in `main.rs`, which captures `formation_core::Env::from_process()` and returns the `ExitCode` from `formation::run`.
- `formation::run` in `lib.rs`, which parses `cli::Cli`, initializes logging for non-hook commands, records terminal attachment, snapshots the wake and update child environments and the current executable, and passes the parsed command and those host ports to `command::dispatch`.
- `command::dispatch` in `command/mod.rs`, which routes each `Command` variant to its `command::*` handler.
