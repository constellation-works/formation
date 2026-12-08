---
type: architecture
summary: End-to-end data flow across Formation's crates and links to each component architecture page.
created_date: 2026-12-08
updated_date: 2026-12-08
---

# Formation architecture overview

Formation coordinates desktop and headless agent sessions across a three-layer Rust workspace: the CLI surface (`formation`), the application core (`formation-core`), and transactional persistence (`formation-store`). See [ARCHITECTURE.md](../../ARCHITECTURE.md) for the layering rules and component dependency table, and the [Formation overview](../design/0-formation/1_overview.md) and [feature board](../design/FEATURES.md) for design intent.

## Component pages

- [formation](formation.md): CLI composition root, argument parsing, host ports and output rendering.
- [formation-core](formation-core.md): Subject applications, domain rules, composition and shared execution runtime.
- [formation-store](formation-store.md): Record contracts, SQLite schema, transactional repositories and session pointers.

## Follow a message

1. The [executable](../../crates/formation/src/main.rs) captures the environment once. The [mail handler](../../crates/formation/src/command/mail/mod.rs) applies `--room` and `--as` options and translates clap arguments into a typed app command. The output module owns JSON payloads, rendering and diagnostics. It resolves the output mode itself and takes tables, width and colour from the shared kit's `cw-cli`, with the environment snapshot from `cw-app`.
2. The [mail app](../../crates/formation-core/src/app/mail/mod.rs) enters through the [shared runtime](../../crates/formation-core/src/runtime/exec.rs). Composition resolves the room (name or path), caller session id and seat; for mail, request and grant it treats a terminal call with no agent session and no `--as` as the reserved `admiral` seat. The runtime supplies context, the clock and a guard that records the outcome of join, send and acknowledge commands. Audit events include structured input evidence, with placeholders for protected values such as message bodies. Hook deliveries record their input evidence and outcome in the transaction that marks the receipt delivered.
3. The [send flow](../../crates/formation-core/src/app/mail/send.rs) validates input, refreshes the sender, and resolves recipient membership, replay and `held` presence in the same write transaction that inserts the envelope. After committing new mail, ordinary send and the leased watch reader use the same [wake decision](../../crates/formation-core/src/app/wake.rs). The CLI launches the bounded queue command after the wake claim commits. The inbox flow releases each snapshot before sleeping. Presence renewals for inbox and who calls are operational heartbeats.
4. The [store](../../crates/formation-store/src/store.rs) exposes snapshots, transactions and session pointer files. Each repository owns one record's queries and mappings. The SQLite driver opens the database through `cw-sqlite`; its [schema](../../crates/formation-store/src/driver/sqlite/schema/mod.rs) lists append-only steps from modules for rooms, seats, messages, requests, grants, rules, watches and audit events. The session repository uses `cw-fs` to read and write private session files. A join from a provider session holds that session's advisory lock while it replaces the pointer and, if the join fails, puts it back. That lock is taken before the room database's write lock, and no path takes the two in the other order (STD-03 §R3). Callers never receive a database connection. Existing room files retain their published table names, seats and messages, and upgrade in place for compatibility with the original inbox format (STD-12 §R1).

The [roster app](../../crates/formation-core/src/app/roster/mod.rs) follows the same dispatch boundary. Validation runs offline. List discovers rooms through composition and opens a strict snapshot of each, without creating or updating SQLite sidecars. Close and apply check the same room marker inside their write transactions. Mail and roster use the same presence rule.

The [init app](../../crates/formation-core/src/app/init/mod.rs) needs no room. The [CLI handler](../../crates/formation/src/command/init.rs) embeds the plugin payload with `include_bytes!` and passes it in; composition resolves the Formation home and each provider's directory. Provider directories are shared user configuration that `cw_fs` refuses as not private, so the store's [scaffold repository](../../crates/formation-store/src/repository/scaffold.rs) is the one module exempt from the file entries in `clippy.toml`: it never follows a link and refuses anything writable by group or other users. The [update app](../../crates/formation-core/src/app/update/mod.rs) decides the release, owner and verification; its host port in the [CLI handler](../../crates/formation/src/command/update.rs) runs `curl`, `npm` and the new binary's `init` through the supervised-process adapter (`command/common/probe.rs`) with a cleared environment; the core computes SHA-256 in process with `sha2`, and the same scaffold repository renames the verified asset over the executable.
