---
type: architecture
summary: Persistence contracts, SQLite driver and transactional repositories in formation-store.
reader: a contributor adding a record type, SQLite migration, repository query or filesystem adapter
question: what does formation-store own, how are records and storage separated, and how do callers reach stored state?
created_date: 2026-12-08
updated_date: 2026-12-30
---

# formation-store

`formation-store` separates pure record shapes in `contract/` from SQLite and file mechanics in `driver/` and `repository/`, exposing stored state to callers only through `HomeStore`, `HomeSnapshot`, `HomeTx`, `GroupSnapshot`, `GroupTx`, read-only legacy `Store` and `Snapshot`, and `scaffold`.

**Contents**

- [What it owns](#what-it-owns)
- [Main modules](#main-modules)
- [Dependencies](#dependencies)
- [Entry points](#entry-points)

## What it owns

`formation-store` owns Formation record contracts and transactional storage and may import `cw-base`, `cw-fs`, `cw-sqlite`, `time`, `serde`, `serde_json`, `sha2` and `thiserror`.

It persists one versioned per-home database (`formation.sqlite3` via `HomeStore`, `HomeSnapshot`, `HomeTx`, single-group scoped `GroupSnapshot` and `GroupTx`, and explicit cross-group `HomeTransferRead` / `HomeTransferMut`), immutable private verification artifacts under `groups/<id>/artifacts/` with manifest-backed home backup and restore, read-only private local **rooms** of older releases (SQLite-backed mailboxes and rosters, never written by this build) and provider skill or hook scaffolds. Every storage handle stays behind `HomeStore`, `HomeSnapshot`, `HomeTx`, `GroupSnapshot`, `GroupTx`, `Store` and `Snapshot`.

See the [Formation overview](../design/platoon-command/1_overview.md), [platoon-command](../design/platoon-command/2_design.md), [shift-messaging](../design/shift-messaging/2_design.md), [mail-log](../design/mail-log/2_design.md), [seat-folder](../design/_archived/seat-folder/2_design.md), [seat-card](../design/_archived/seat-card/2_design.md), [seat-procedures](../design/_archived/seat-procedures/2_design.md) (removed) and [setup](../design/setup/2_design.md) designs for intent.

`Store::read_compat` is how the CLI reads a room. It refuses a room that holds a group record, which only unreleased builds wrote.
Closed legacy groups are read in place and never written. `HomeStore::restore_home` restores the
home database together with its artifact files, each checked against the backup manifest, into an
empty private directory. A home backup does not cover the legacy rooms.

Handoff storage appends one revision per platoon report or colonel summary. Each revision binds
the author to an active seat generation and records the staffing revision, pinned duty digest
and source-group artifact IDs. A group close freezes the latest drafts, roster, deployed units
and historical occupants before releasing that group's bindings. Existing homes without a
handoff document return no archive.

## Main modules

| Unit | Ownership and allowed imports |
| --- | --- |
| `contract/` | Owns Formation record shapes and may import only `std`, `serde`, `serde_json` and `time`. |
| `driver/` | Owns persistence mechanism setup and may import `contract`, `error`, `cw-base`, `cw-fs` and `cw-sqlite`. |
| `error.rs` | Owns typed storage failures translated at the store boundary and may import `cw-base`, `cw-fs`, `cw-sqlite`, `thiserror` and `serde_json`. |
| `repository/` | Owns record repositories over read and write transactions and may import `contract`, `driver`, `error`, `cw-base`, `cw-fs`, `cw-sqlite`, `serde`, `serde_json`, `sha2` and `time`. |
| `store.rs` | Owns the store facades over read-only legacy room snapshots and home transactions and may import `contract`, `driver`, `error`, `repository`, `cw-base`, `cw-fs` and `cw-sqlite`. |

```
contract/
driver/
error.rs
repository/
store.rs
```

`scripts/check-architecture-map.sh` fails when a unit's production code imports a unit or an external crate that its sentence does not name.

### What each unit holds

| Unit | Contents |
| --- | --- |
| `contract/` | Pure record shapes (`artifact`, `audit`, `card`, `duty`, `grant`, `group`, `handoff`, `home`, `message`, `redaction`, `request`, `roster`, `rule`, `watch`), `HookProvider`, `ADMIRAL`, home store constants and coordination/transfer/artifact/WAL-maintenance records (`HOME_DB_FILENAME`, `HOME_FORMAT_VERSION`, `HomeStoreInfo`, `HomeWalFileBytes`, `WalCheckpointMode`, `WalCheckpointFrames`, `WalMaintenanceOutcome`, `WalMaintenanceReport`, `CloseGroupMaintenance`, `CloseGroupOutcome`, `OpeningAttemptRecord`, `GroupSeatState`, `SeatBindResult`, `SeatHistoryEvent`, `SeatHistoryEntry`, `TransferKind`, `TransferAuthorization`, `TransferSession`, `SessionTransferOutcome`, `TransferRequest`, `TransferRecord`, `ArtifactRecord`, `ArtifactRef`, `ArtifactAttribution`, `ArtifactVisibility`, `ArtifactAccess`, `ArtifactVerification`, `HomeBackupManifest`, `HomeRestoreReport`) and identifier validators (`ArtifactId`, `ArtifactOperationId`, `ArtifactFileName`, `GroupId`, `OpeningAttempt`, `SessionId`, `identifier`, `bounded_identifier`, `artifact_id`, `artifact_operation_id`, `artifact_file_name`, `group_id`, `opening_attempt`, `session_id`, `is_valid_sha256_hex`). `contract/roster.rs` holds the one primary-plus-list workspace traversal that the owned and borrowed roster views share |
| `driver/` | SQLite opening (`driver/sqlite/mod.rs`), schema version checks, ordered migrations under `driver/sqlite/schema/`, `PRAGMA synchronous=FULL` verification and WAL checkpoint helpers. Each is listed under [Driver contents](#driver-contents). |
| `error.rs` | `Failure` enum mapping file, SQLite, missing-room/home, invalid-home-path, JSON-encoding, roster-position overflow (reported as `procedure_state`), request-timestamp, scaffold, home/group fencing/format/plan/revision/lifecycle, seat-generation/retirement, cross-group conflict, transfer-authorization, artifact authorization/conflict/verification and backup/restore errors to `cw_base::Error` |
| `repository/` | Read-only legacy-room readers (including closure reads and interim-group refusal), group rows, per-home persistence, WAL maintenance, verification artifacts and scaffold files. Each file is listed under [Repository contents](#repository-contents). |
| `store.rs` | The read-only `Store` facade for legacy rooms and the `HomeStore` facade for one versioned `formation.sqlite3` per home. Their methods are listed under [Store facade methods](#store-facade-methods). |

### Driver contents

| Part | Holds |
| --- | --- |
| Opening | `driver/sqlite/mod.rs` opens per-room `inbox.sqlite3` and per-home `formation.sqlite3` with a bounded write lock wait: 5 seconds by default, configurable on `HomeStore`. |
| Schema | Opening checks the schema version and applies ordered migrations under `driver/sqlite/schema/`. |
| WAL checkpoints | `checkpoint_passive` via `cw_sqlite::Writer::connection()` and `checkpoint_truncate` via `cw_sqlite::Writer::checkpoint_truncate()`. `is_synchronous_full` verifies `PRAGMA synchronous=FULL` for `maintain_wal_passive` and `reclaim_idle_wal`. |
| `cw-sqlite` 0.3.0 gaps | The WAL helpers bridge gaps: no passive checkpoint wrapper, no frame-count return from `checkpoint_truncate`, and no public `open_existing_writer`. |

### Store facade methods

- `Store`, the read-only facade for legacy rooms: `open`, `check_rooms`, `read_compat`, `is_closed`, `room_names`.
- `HomeStore`, the facade for one versioned `formation.sqlite3` per home: `open`, `create`, `restore_home`, `with_lock_wait`, `root`, `db_path`, `preflight`, `check`, `wal_file_bytes`, `maintain_wal_passive`, `reclaim_idle_wal`, `open_group`, `close_group`, `read`, `read_strict`, `read_compat`, `write`, `hold_seat_start`, `write_group`, `save_artifact`, `save_artifact_at_revision`, `stage_artifact_at_revision`, `verify_artifact`, `verify_group_artifacts`, `read_artifact_bytes`, `has_saved_files`, `artifact_path`, `backup_home`.

### Repository contents

| Part | Holds |
| --- | --- |
| Record access | Read-only legacy-room SQLite readers behind `Snapshot`, and read/write per-home repositories behind `HomeSnapshot`, `HomeTx`, `GroupSnapshot` and `GroupTx`. |
| `repository/audit.rs`, `card.rs`, `grant.rs`, `message.rs`, `request.rs`, `roster.rs`, `rule.rs`, `seat.rs`, `watch.rs` and `watch_reader.rs` | Legacy-room record reads, with the read types and row mapping that per-home repositories reuse. |
| `repository/duty.rs` and `repository/handoff.rs` | Per-home duty events, and handoff drafts and archives. |
| `repository/room.rs` | Legacy-room closure reads and interim-group refusal. |
| `repository/group.rs` | Group record and history rows. |
| `repository/home.rs` and `repository/home/` | Per-home multi-group persistence, single-group scoped coordination repositories, explicit cross-group transfers and bounded WAL maintenance (`wal_file_bytes`, `maintain_wal_passive`, `reclaim_idle_wal`). |
| `repository/artifact.rs` | Durable verification artifact staging, private publication, integrity verification and manifest-backed home backup and restore. |
| `repository/home_db.rs` | `HomeDb`, the crate-private handle on one home: validated binding, lock wait, read snapshots and write transactions. `HomeStore` wraps it, and `repository/artifact.rs` takes it for operations that span several transactions. |
| `repository/start_hold.rs` | Per-seat advisory start lock files under `<home>/starts/<group id>/` backing `HomeStore::hold_seat_start`. |
| `repository/scaffold.rs` | `scaffold` file operations, including `lstat`-only `file_len`, which bridges the `cw-fs` 0.1.1 gap where `inspect_file` returns no byte length. |

`RosterSeat::assigned_workspace_names` borrows the primary-first workspace list that the owned `assigned_workspaces` deduplicates.

### Schema migrations

`driver/sqlite/schema/mod.rs` holds the two append-only migration step lists: `MIGRATIONS` for per-room `inbox.sqlite3` databases (drawing named steps from eleven record-family modules: `room`, `seat`, `message`, `request`, `grant`, `group`, `rule`, `card`, `watch`, `audit` and inert `procedure`, kept immutable once shipped) and `HOME_MIGRATIONS` for per-home `formation.sqlite3` databases (`home::CREATE` for `home_store`, `group_record`, `opening_attempt` and `group_history`, `home::COORDINATION` for singular-named `(group_id, ...)`-keyed coordination tables: `group_sequence`, `group_seat`, `group_hook_waiter`, `group_message`, `group_audit`, `group_roster_seat`, `group_roster_seat_workspace`, `group_roster_application`, `group_roster_route`, `group_roster_workspace`, `group_seat_card`, `group_seat_card_line`, `group_grant`, `group_house_catalog`, `group_request`, `group_house_subject`, `group_rule`, `group_watch_set`, `group_watch_handover`, `group_watch_failure`, `group_watch_participant`, `group_watch_reader`, `group_watch_notice` and `group_transfer`, `home::SESSION_ROUTING` for indexed host-session routing in `group_session_route` and immutable occupant generation history in `group_seat_history`, `artifact::CREATE` for durable verification artifact metadata in `group_artifact`, `duty::CREATE` for group-scoped phase history in `group_duty_event`, `home::STAFFING` for `group_duty_snapshot`, `group_plan` and `group_seat_start`, `home::UNIT` for `group_unit` and `group_unit_private`, `home::MODE` for `group_mode`, `home::IMPORT` for `group_import`, which no code reads or writes any more, and `handoff::CREATE` / `handoff::PREDECESSOR` for `group_handoff_draft`, `group_handoff_archive` and `group_predecessor`; `home::ROSTER_UNIT` alters `group_roster_seat`, `home::PICKUP`, `home::PICKUP_ASSIGNMENT`, `home::PICKUP_REPLACE` and `home::PICKUP_INTENT` alter or backfill `group_seat_start`, and `home::SEAT_PRIOR_SEEN` adds `prior_seen` to `group_seat_history`, the outgoing occupant's last presence, read by `GroupSeatsRead::last_seen`).

One module can create several tables. For example, `seat` creates `seats`, `hook_waiter`, the original roster tables (`roster_seat`, `roster_application`) and `roster_seat_workspace`; the append-only `card` step adds roster metadata columns plus `roster_route`, `roster_workspace`, `seat_card` and `seat_card_line`; `group` adds `group_record` and `group_history` (advancing `user_version` so pre-change writers reject new writable group stores); and `procedure` still creates `procedure_catalog`, `procedure_step_def`, `procedure_step`, `procedure_binding`, `seat_incarnation`, `procedure_phase_run`, `procedure_attempt` and `procedure_handoff`.

### Provider scaffolding

`cw-fs` enforces private permissions for Formation's own data directory, whereas provider configuration directories are shared user configuration (commonly `0755` or `0644`).

`repository/scaffold.rs` is therefore the sole module exempt from the file rules in `clippy.toml`. Its `inspect` and `read_owned` checks avoid symbolic links and refuse entries writable by group or other users; `peek`, `read` and `read_for_replace` skip that write-bit check, and `durable_replace` performs locked binary replacement for `formation update`.

Links are followed by `canonical`, `is_executable`, `chmod`, and `write`'s mode-setting step (`set_mode` via `std::fs::set_permissions`). `inspect`, `peek` and `read` open by path after `lstat` without rechecking file identity, so a swap in that window is followed; `read_owned` (on its shared-mode path) and `read_for_replace` recheck identity.

## Dependencies

| Kind | Crates |
| --- | --- |
| Workspace | None (lowest layer in [ARCHITECTURE.md](../../ARCHITECTURE.md)) |
| Shared kit | `cw-base`, `cw-fs`, `cw-sqlite` (`cw-testkit` in dev-dependencies only) |
| External | `time`, `thiserror`, `serde`, `serde_json`, `sha2` |

### Internal boundaries

[The Rust dependency test](../../crates/formation/tests/dependency_direction.rs) checks contract imports, access to SQLite through the kit and the ban on public SQLite re-exports. [The shell script](../../scripts/check-dependency-direction.sh) checks crate edges, layout, contract naming and clock rules, schema ownership and names in other public items. Clippy enforces file access.

| Boundary | Rule |
| --- | --- |
| Pure contracts | `contract/` does no I/O, reads no clock and never imports `driver/`, `repository/`, `store.rs`, `cw-fs` or `cw-sqlite` |
| Schema ownership | DDL statements live only in `driver/sqlite/schema/`, and only `driver/sqlite/schema/mod.rs` holds the ordered step list |
| Hidden SQLite types | No public item exposes `rusqlite` or `cw_sqlite` types; internal code reaches `rusqlite` only via `cw_sqlite::rusqlite` |
| File access | Private files go through `cw-fs`; only `repository/scaffold.rs` is exempt from `clippy.toml` file rules for shared provider directories and binary replacement |

## Entry points

| Entry point | Location | Purpose |
| --- | --- | --- |
| `HomeStore` | `store.rs` (re-exported in `lib.rs`) | `open`, `create`, `restore_home`, `with_lock_wait`, `root`, `db_path`, `preflight`, `check`, `wal_file_bytes`, `maintain_wal_passive`, `reclaim_idle_wal`, `open_group`, `close_group`, `read`, `read_strict`, `read_compat`, `write`, `hold_seat_start`, `write_group`, `save_artifact`, `save_artifact_at_revision`, `stage_artifact_at_revision`, `verify_artifact`, `verify_group_artifacts`, `read_artifact_bytes`, `has_saved_files`, `artifact_path` and `backup_home` |
| `HomeSnapshot` | `repository/mod.rs` (re-exported in `lib.rs`) | Read-only accessors for `predecessor`, `info`, ID-keyed `groups` (`HomeGroupRead`), single-group scoped `group` (`GroupSnapshot`), indexed `session_route`, `verify_session_route`, `session_history`, `transfers` (`HomeTransferRead`) and `artifacts` (`HomeArtifactRead`) |
| `HomeTx` | `repository/mod.rs` (re-exported in `lib.rs`) | Transactional accessors for `predecessor`, ID-keyed `groups` (`HomeGroupMut`), single-group scoped `group` (`GroupTx`), `artifact_record`, `publish_staged_artifact`, indexed `session_route`, `verify_session_route` and explicit cross-group `transfer` (`HomeTransferMut`) |
| `GroupSnapshot` and `GroupTx` | `repository/mod.rs` (re-exported in `lib.rs`) | Single-group scoped read/write accessors for `group_id`, `record`, `seats`, `roster`, `cards`, `grants`, `rules`, `requests`, `messages`, `watch`, `watch_reader` (`GroupTx`), `hook_waiter`, `audit`, duty history (`duty_history`, `append_duty`), `artifacts` (`GroupArtifactRead`), `pinned_duty`, `plan`, seat-start, unit, mode-checkpoint and handoff accessors |
| `Store` | `store.rs` (re-exported in `lib.rs`) | Read-only legacy room entry points: `open`, `check_rooms`, `read_compat`, `is_closed` and `room_names` |
| `Snapshot` | `repository/mod.rs` (re-exported in `lib.rs`) | Read-only accessors for `closure`, `first_join`, `roster`, `cards`, `grants`, `rules`, `requests`, `seats`, `watch` and `messages` |
| `contract` and roster/group/session/artifact exports | `contract/mod.rs` (re-exported in `lib.rs`) | Record shapes plus `DecodeError`, `Role`, `Roster`, `decode`, `ArtifactFileName`, `ArtifactId`, `ArtifactOperationId`, `InvalidArtifactFileName`, `InvalidArtifactId`, `InvalidArtifactOperationId`, `GroupId`, `InvalidGroupId`, `OpeningAttempt`, `InvalidOpeningAttempt`, `InvalidSessionId` and `SessionId` |
| `scaffold` | `repository/scaffold.rs` (re-exported in `lib.rs`) | Safe provider-directory file ops, `init` lock and durable executable replacement for `formation init` and `formation update` |
