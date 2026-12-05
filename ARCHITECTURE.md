---
type: architecture
summary: Crate layering, the dependency gate and how a message flows through Formation.
created_date: 2026-11-24
updated_date: 2026-12-05
---

# Formation architecture

Formation follows the app layout in the [Constellation Rust CLI template](https://github.com/constellation-works/rust-cli-template/tree/e67dfde). The workspace pins the shared kit crates to one satellites revision. [The dependency gate](scripts/check-dependency-direction.sh) checks crate edges, module boundaries, schema ownership and the presence of the scaffold. [The architecture-map gate](scripts/check-architecture-map.sh) checks the unit map below (STD-02 R43).

## Follow a message

1. The [executable](crates/formation/src/main.rs) captures the environment once. The [mail handler](crates/formation/src/command/mail/mod.rs) applies `--room` and `--as` options and translates clap arguments into a typed app command. The output module owns JSON payloads, rendering and diagnostics. It resolves the output mode itself and takes tables, width and colour from the shared kit's `cw-cli`, with the environment snapshot from `cw-app`.
2. The [mail app](crates/formation-core/src/app/mail/mod.rs) enters through the [shared runtime](crates/formation-core/src/runtime/exec.rs). Composition resolves the room (name or path), caller session id and seat; for mail, request and grant it treats a terminal call with no agent session and no `--as` as the reserved `admiral` seat. The runtime supplies context, the clock and a guard that records the outcome of join, send and acknowledge commands. Audit events include structured input evidence, with placeholders for protected values such as message bodies. Hook deliveries record their input evidence and outcome in the transaction that marks the receipt delivered.
3. The [send flow](crates/formation-core/src/app/mail/send.rs) validates input, refreshes the sender, and resolves recipient membership, replay and `held` presence in the same write transaction that inserts the envelope. After committing new mail, ordinary send and the leased watch reader use the same [wake decision](crates/formation-core/src/app/wake.rs). The CLI launches the bounded queue command after the wake claim commits. The inbox flow releases each snapshot before sleeping. Presence renewals for inbox and who calls are operational heartbeats.
4. The [store](crates/formation-store/src/store.rs) exposes snapshots, transactions and session pointer files. Each repository owns one record's queries and mappings. The SQLite driver opens the database through `cw-sqlite`; its [schema](crates/formation-store/src/driver/sqlite/schema/mod.rs) lists append-only steps from modules for rooms, seats, messages, requests, grants, watches and audit events. The session repository uses `cw-fs` to read and write private session files. A join from a provider session holds that session's advisory lock while it replaces the pointer and, if the join fails, puts it back. That lock is taken before the room database's write lock, and no path takes the two in the other order (STD-03 §R3). Callers never receive a database connection. Existing room files retain their published table names, seats and messages, and upgrade in place for compatibility with the original inbox format (STD-12 §R1).

The [roster app](crates/formation-core/src/app/roster/mod.rs) follows the same
dispatch boundary. Validation runs offline. List discovers rooms through
composition and opens a strict snapshot of each, without creating or updating
SQLite sidecars. Close and apply check the same room marker inside their
write transactions. Mail and roster use the same presence rule.

The [init app](crates/formation-core/src/app/init/mod.rs) needs no room. The
[CLI handler](crates/formation/src/command/init.rs) embeds the plugin payload
with `include_bytes!` and passes it in; composition resolves the Formation
home and each provider's directory. Provider directories are shared user
configuration that `cw_fs` refuses as not private, so the store's
[scaffold repository](crates/formation-store/src/repository/scaffold.rs) is the
one module exempt from the file entries in `clippy.toml`: it never follows a
link and refuses anything writable by group or other users. The
[update app](crates/formation-core/src/app/update/mod.rs) decides the release,
owner and verification; its host port in the
[CLI handler](crates/formation/src/command/update.rs) runs `curl`,
`npm` and the new binary's `init` through the supervised-process adapter
(`command/common/probe.rs`) with a cleared environment; the core computes
SHA-256 in process with `sha2`, and the same scaffold repository renames the
verified asset over the executable.

## Unit map (STD-02 R43)

Each crate and each top-level module below owns one sentence stating what it owns and the units it may import. The unit's first-line `//!` doc comment states the same sentence. Every unit may import `std`. Each sentence names every other allowed crate or sibling unit, and [the architecture-map gate](scripts/check-architecture-map.sh) fails when a unit's production code imports a crate its sentence does not name or its first-line `//!` comment differs from the sentence. New code goes in the lowest unit whose sentence covers it and that needs no new upward import to hold it.

## `formation-store` — persistence

`formation-store` owns Formation record contracts and transactional storage and may import `cw-base`, `cw-fs`, `cw-sqlite`, `time`, `serde`, `serde_json` and `thiserror`.

| Unit | Ownership and allowed imports |
| --- | --- |
| `contract/` | Owns Formation record shapes and may import only `std`, `serde`, `serde_json` and `time`. |
| `driver/` | Owns persistence mechanism setup and may import `contract`, `error`, `cw-base`, `cw-fs` and `cw-sqlite`. |
| `error.rs` | Owns typed storage failures translated at the store boundary and may import `cw-base`, `cw-fs`, `cw-sqlite`, `thiserror` and `serde_json`. |
| `repository/` | Owns record repositories over read and write transactions and may import `contract`, `driver`, `error`, `cw-base`, `cw-fs`, `cw-sqlite`, `serde`, `serde_json` and `time`. |
| `store.rs` | Owns the room facade over snapshots, transactions and session pointers and may import `contract`, `driver`, `error`, `repository`, `cw-base`, `cw-fs` and `cw-sqlite`. |

```
contract/
driver/
error.rs
repository/
store.rs
```

## `formation-core` — application

`formation-core` owns Formation apps and their shared runtime and may import `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2` and `thiserror`.

| Unit | Ownership and allowed imports |
| --- | --- |
| `app/` | Owns Formation application entry points and may import `composition`, `runtime`, `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2` and `thiserror`. |
| `composition.rs` (`composition/`) | Owns the process environment captured once and composed per invocation and may import `formation-store`, `cw-base`, `thiserror`, `serde` and `serde_json`. |
| `runtime/` | Owns the shared execution context for offline and room commands and may import `composition`, `formation-store`, `cw-base`, `time` and `tracing`. |

```
app/
composition.rs
composition/
runtime/
```

## `formation` — surface

`formation` owns CLI composition, dispatch and output and may import `formation-core`, `cw-app`, `cw-cli`, `clap`, `serde`, `serde_json`, `time`, `tracing-subscriber`, `unicode-width` and (on Unix) `libc`.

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

## Adding a command

Add arguments and presentation mapping in the CLI, a command, outcome and flow under the owning core app, and record operations in the appropriate store repository. Keep policy in the app and infrastructure in the shared kit. Run the dependency gate and exercise the command through its public entry point. [Development gates](docs/development.md)
