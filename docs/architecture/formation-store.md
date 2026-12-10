---
type: architecture
summary: Persistence contracts, SQLite driver and transactional repositories in formation-store.
created_date: 2026-12-08
updated_date: 2026-12-10
---

# formation-store

## What it owns

`formation-store` owns Formation record contracts and transactional storage and may import `cw-base`, `cw-fs`, `cw-sqlite`, `time`, `serde`, `serde_json` and `thiserror`.

It stores private local rooms in SQLite, session pointer files in the sessions directory, per-seat private folders, and provider skill/hook scaffolds, while keeping storage mechanisms behind `Store`, `Snapshot`, and `Tx`. See the [Formation overview](../design/0-formation/1_overview.md), [shift-messaging](../design/shift-messaging/2_design.md), [mail-log](../design/mail-log/2_design.md), [seat-folder](../design/seat-folder/2_design.md), and [setup](../design/setup/2_design.md) design docs for intent.

## Main modules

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

- `contract/`: Pure record shapes (`audit`, `card`, `grant`, `message`, `request`, `roster`, `rule`, `watch`) and identifier validators (`SessionId`, `ADMIRAL`).
- `driver/`: SQLite connection setup and the ordered schema step list in `driver/sqlite/schema/mod.rs` with one module per record family (`room`, `seat`, `message`, `request`, `grant`, `rule`, `card`, `watch`, `audit`); a module can create several tables, such as `seat` for `seats`, `hook_waiter` and the original roster tables. The append-only `card` step adds roster metadata and filed card records.
- `error.rs`: `Failure` enum mapping file, SQLite, lock, and scaffold errors to `cw_base::Error`.
- `repository/`: Per-record readers and mutators (`Snapshot` and `Tx`), session pointer locks, private `seat_dir`, and `scaffold` for shared provider directories and binary replacement.
- `store.rs`: The `Store` facade opening, creating, reading (`read` / `read_strict`), and committing atomic `write` closures.

## Dependencies

- **Workspace crates:** none (lowest layer in [ARCHITECTURE.md](../../ARCHITECTURE.md)).
- **Shared kit:** `cw-base`, `cw-fs`, `cw-sqlite` (`cw-testkit` in dev-dependencies only).
- **External crates:** `time`, `thiserror`, `serde`, `serde_json`.
- **Internal boundaries:** enforced by [the dependency gate](../../scripts/check-dependency-direction.sh) — `contract/` never performs I/O or imports `driver/`, `repository/`, `store.rs`, `cw-fs`, or `cw-sqlite`; schema DDL lives solely in `driver/sqlite/schema/`; no public item exposes `rusqlite` or `cw_sqlite` types; `repository/scaffold.rs` is the sole module exempt from `clippy.toml` file rules so it can safely install into shared provider directories.

## Entry points

- `Store` in `store.rs` (`Store::open`, `Store::create`, `Store::read`, `Store::read_strict`, `Store::write`, `Store::room_names`, `Store::session_room`, `Store::lock_session`, `Store::seat_dir`), re-exported from `lib.rs`.
- `Snapshot` and `Tx` in `repository/mod.rs`, exposing typed accessors for rooms, seats, messages, rosters, cards, grants, rules, requests, watches, hook waiters, and audit events.
- `contract` module and `contract::roster::decode` / `SessionId`, re-exported from `lib.rs`.
- `repository::scaffold` in `repository/scaffold.rs`, re-exported as `scaffold` from `lib.rs` for `formation init` and `formation update`.
