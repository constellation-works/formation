---
type: architecture
summary: End-to-end data flow across Formation's crates and links to each component architecture page.
reader: a contributor new to the codebase
question: how does a command flow through Formation's crates, and which page covers each crate?
created_date: 2026-12-08
updated_date: 2026-12-31
---

# Formation architecture overview

This page lists Formation's component architecture guides and traces how commands flow across the workspace for contributors new to the codebase.

Formation coordinates desktop and headless agent sessions during a **shift** (a period of coordinated work) through a private local **room** where each participant holds a named **seat**. See [ARCHITECTURE.md](../../ARCHITECTURE.md) for the layering rules and dependency table, and the [Formation overview](../design/0-formation/1_overview.md) and [feature board](../design/FEATURES.md) for design intent.

## Component pages

- [formation](formation.md): CLI entry points, argument parsing, host subprocess adapters and terminal or JSON output rendering.
- [formation-core](formation-core.md): Subject applications, pure domain rules, environment composition and the shared execution runtime.
- [formation-store](formation-store.md): Record contracts, SQLite migrations, transactional repositories and host scaffolding.

## Follow a message

A `formation mail send` call crosses all three layers in four steps:

1. **Surface (`formation`):** The [executable](../../crates/formation/src/main.rs) captures the environment once, and the [mail handler](../../crates/formation/src/command/mail/mod.rs) translates CLI flags into a typed app command and renders the result.
2. **Runtime and composition (`formation-core`):** The [mail app](../../crates/formation-core/src/app/mail/mod.rs) enters [the shared runtime](../../crates/formation-core/src/runtime/exec.rs), which resolves the group, caller seat and clock, and attaches an audit guard.
3. **Send flow and wake (`formation-core`):** The [send flow](../../crates/formation-core/src/app/mail/send.rs) validates and commits the envelope, then calls [the wake decision](../../crates/formation-core/src/app/wake.rs) so the CLI can queue an idle Codex session.
4. **Persistence (`formation-store`):** The [store](../../crates/formation-store/src/store.rs) runs the transaction against SQLite through `cw-sqlite`, without exposing a database connection.

### Surface parsing and output

The [mail handler](../../crates/formation/src/command/mail/mod.rs) applies `--group` and `--as` over the captured environment and maps `clap` arguments into a typed `mail::Command`.

The output module owns JSON payloads, human tables and diagnostics. It resolves the output mode itself (`--json`, `FORMATION_FORMAT` or terminal attachment) and takes table layout, width and colour from the **shared kit** (`cw-cli`), backed by the environment snapshot from `cw-app`.

### Composition, the general and auditing

Composition resolves the target group, caller session id and seat. For `mail`, `request`, `grant`, `status`, `group` and `watch`, a terminal call with no agent session and no `--as` resolves as the reserved `general` (the human operator). A closed legacy room, named or given by path, resolves to a read-only target.

The runtime supplies execution context, the UTC clock and a fail-open audit guard for selected commands across apps: writes such as `mail` join, leave, send and acknowledge, `grant` or `house` writes, `request` changes and `watch` set mutations, plus the general's `mail who` and `inbox` reads.

Audit events record structured input evidence, replacing protected values such as message bodies with redacted placeholders. **Hook** deliveries (injecting unread mail into a host client) write their audit records inside the same database transaction as their effects.

### Send, wake and inbox polling

Inside one write transaction, the [send flow](../../crates/formation-core/src/app/mail/send.rs) validates the input, refreshes the sender's **presence** (last-seen timestamp) and checks recipient membership, duplicate replay and `held` presence (whether a process was recently waiting on the recipient's mailbox) before inserting the envelope and returning its **receipt** (sequence number).

After committing new mail, five paths share [the wake decision](../../crates/formation-core/src/app/wake.rs): `mail` send, the leased **watch** (timed probe) reader, `watch` set notifications, `grant` notifications and `request` notifications. Once a wake claim commits, the CLI launches the bounded queue command through a **host port** (an adapter that supervises an external subprocess).

The inbox flow releases each read snapshot before sleeping between polls. Presence renewals during `mail inbox` and `mail who` act as operational heartbeats.

### Storage, locks and compatibility

Each repository in `formation-store` owns one record family's SQL queries and row mappings. The SQLite driver opens the room database through `cw-sqlite`, and its [schema](../../crates/formation-store/src/driver/sqlite/schema/mod.rs) lists append-only migration steps from fifteen modules: rooms, seats, messages, requests, grants, rules, seat cards, watches, audit events, the inert tables of the removed seat procedures, artifacts, duty events, handoffs, versioned groups and the per-home database.

A `mail join` from a provider session follows [the join flow](../../crates/formation-core/src/app/mail/join.rs) inside one home write transaction. That transaction binds the seat, its occupant generation and the indexed host session route, and appends seat history, then commits atomically; an absent group is refused until `group add` opens it. The join creates no session pointer file, lock file or per-seat folder. Later calls and hook delivery resolve the same binding from the home database's session route ([composition](../../crates/formation-core/src/composition.rs)), not from a file.

For an explicitly linked Scribe group with a session and host port, a `mail join` that prepares a Scribe membership request runs it after that commit. If Scribe cannot confirm the membership, the committed Formation binding stays in place. A repeat join by the session that already holds the seat returns `unchanged` without another request, unless the seat's host start has advanced past planning.

Older releases kept one pointer file per session in the Formation home. Nothing reads or writes those files now, and they can stay. Callers never receive a database connection. Existing room files keep their published `seats` and `messages` table names. This build reads them in place without migrating them, for compatibility with the original inbox format (STD-12 §R1).

## Group and roster commands

The [group app](../../crates/formation-core/src/app/group/mod.rs) handles the `group` rows and the [roster app](../../crates/formation-core/src/app/roster/mod.rs) handles the `roster` rows; both enter through the same runtime dispatch boundary and use the same presence rule as mail.

| Command | Storage access | Behavior |
| --- | --- | --- |
| `group check` | None (offline) | Validates a plan without opening a group |
| `group list` | Read snapshots | Reads the home database, then each legacy room, through the compatibility reader. Reads change no row or database file; the sidecar exceptions follow the table |
| `roster list` and `roster show` | Read snapshot | Show seats and briefs without renewing presence, from a group or a closed legacy room |
| `group apply` and `group close` | Write transaction | Recheck the group's revision and state inside the write transaction |

The compatibility reader (`HomeStore::read_compat` for the home database, `Store::read_compat` for a legacy room) first opens a database strictly: read-only, creating no file, when its `-wal` and `-shm` are both present and the index opens read-only. When one is missing or the index needs recovery, it falls back:

- A legacy room with no `-wal` file is read from its database file alone, with no file created.
- The home database, and a legacy room with a `-wal` file, use the ordinary reader. In a directory the process can write, that reader may create a missing `-wal` or `-shm`, or rewrite an index that needs recovery, so that it sees the committed rows in the log. For a legacy room, only the `-shm` can appear this way.
- In a directory the process cannot write, the reader writes nothing.

The [usage guide](../usage.md) states the legacy-room case for operators.

## Setup and self-update

Both setup commands run offline with respect to rooms and operate on the Formation home, provider configuration directories or the executable itself.

### Installing skills and hooks

The [init app](../../crates/formation-core/src/app/init/mod.rs) needs no room. Its [CLI handler](../../crates/formation/src/command/init.rs) embeds the plugin payload at compile time (`include_bytes!` and `include_str!`) and passes it in, while composition resolves the Formation home and each provider's configuration directory.

Provider directories are shared user configuration that `cw-fs` refuses as not private. The store's [scaffold repository](../../crates/formation-store/src/repository/scaffold.rs) is therefore the one module exempt from the file rules in `clippy.toml`. Its `inspect` and `read_owned` checks avoid symbolic links and refuse entries writable by group or other users; `peek`, `read` and `read_for_replace` skip that write-bit check.

Links are followed by `canonical`, `is_executable`, `chmod`, and `write`'s mode-setting step (`set_mode` via `std::fs::set_permissions`). `inspect`, `peek` and `read` open by path after `lstat` without rechecking file identity, so a swap in that window is followed; `read_owned` (on its shared-mode path) and `read_for_replace` recheck identity.

### Updating the binary

The [update app](../../crates/formation-core/src/app/update/mod.rs) selects the target release, verifies executable ownership and computes SHA-256 digests in process with `sha2`.

Its host port in the [CLI handler](../../crates/formation/src/command/update.rs) runs `curl`, `openssl` (to verify the signed release checksum list) and the new binary's `init` through the supervised-process adapter (`command/common/probe.rs`) using a cleared environment with an explicit allowlist. It never runs `npm`. The scaffold repository then renames the verified binary over the executable, the binary inside an npm package included.
