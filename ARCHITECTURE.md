---
type: architecture
summary: Crate layering, the component dependency table and links to Formation's architecture pages.
created_date: 2026-11-24
updated_date: 2026-12-30
---

# Formation architecture

This page maps Formation's three crate layers, their dependency boundaries and the gates that enforce them.

Formation follows the app layout in the [Constellation Rust CLI template](https://github.com/constellation-works/rust-cli-template/tree/e67dfde) and pins its shared kit crates (`cw-*`) to the exact versions declared in the workspace manifest, `Cargo.toml`. Read the [architecture overview](docs/architecture/README.md) for the end-to-end message flow, and the component pages below for each crate's module map (STD-09 §R21, §R23).

`make structure` runs two dependency checks. [The shell script](scripts/check-dependency-direction.sh) checks Cargo edges, layout, schema ownership and naming rules. [The Rust test](crates/formation/tests/dependency_direction.rs) uses `syn` to check module imports, application order and paths such as `std::net`, including paths written in macro arguments.

[The architecture-map gate](scripts/check-architecture-map.sh) verifies each component page's unit map and `//!` import sentences against the source (STD-02 §R43).

## Layering rules

Dependencies point strictly downward across three layers: **Surface** (`formation`) -> **Application** (`formation-core`) -> **Persistence** (`formation-store`).

| Layer | Crate | Owns | Boundary |
| --- | --- | --- | --- |
| **Surface** | `formation` | CLI argument parsing, typed app-command translation, host subprocess ports, stdout/stderr, terminal probing and rendering via `cw-cli` and `cw-app` | Never opens a store or database |
| **Application** | `formation-core` | Subject workflows, pure rules, process-environment composition and the shared execution runtime (`runtime::exec`) | Reaches storage only through `HomeStore`, `HomeSnapshot`, `HomeTx`, `GroupSnapshot`, `GroupTx`, read-only legacy `Store`/`Snapshot`, and `scaffold`, never files or SQLite directly |
| **Persistence** | `formation-store` | Record contracts, SQLite schema and transactions (`cw-sqlite`), read-only legacy room snapshots, private home files (`cw-fs`) and host scaffold installation | Never exposes a database connection to callers |

Workspace invariants:

- **Lock order:** a seat's start lock (`<home>/starts/<group>/<seat>.lock`) is always taken before the home database's write lock, never in the reverse order. The one reverse-order acquisition, the probe in `guard_start_in_flight` (`formation-core`), takes the start lock without waiting, so it cannot deadlock (STD-03 §R3).
- **No network sockets:** no crate opens a network socket (`std::net`).
- **Test and surface isolation:** `cw-testkit` is dev-only; `formation-store` and `formation-core` never depend on surface, terminal or process-management crates.
- **Placement:** new code goes in the lowest unit whose STD-02 §R43 sentence covers it without adding an upward import.
- **Policy ownership boundary:** operators supply organization-specific policy externally in TOML or JSON house catalogs; Formation validates and applies those catalogs generically with no organization-specific policy in the core.

To add a command, add CLI arguments and output mapping in `formation`, a command, outcome and flow under the owning `formation-core` app, and record operations in `formation-store`; see [Development](docs/development.md).

## Component dependencies

The allowed workspace and kit production edges in this table are enforced by [the dependency gate](scripts/check-dependency-direction.sh), which also bans specific external dependencies. It does not restrict all other external production dependencies. For dev-dependencies, the gate restricts each crate's `cw-*` kit dependencies to its allowed kit crates plus `cw-testkit`, and bars Rust code outside `formation-store` (tests included) from naming `rusqlite` or `cw_sqlite`.

Other non-kit dev-dependency edges are unrestricted. For example, `formation` integration tests build home group state through `formation-store`, an edge that never reaches the production binary.

| Component | Layer | Workspace dependencies | Kit dependencies | Architecture page |
| --- | --- | --- | --- | --- |
| `formation` | Surface | `formation-core` | `cw-app`, `cw-cli` | [formation](docs/architecture/formation.md) |
| `formation-core` | Application | `formation-store` | `cw-base` | [formation-core](docs/architecture/formation-core.md) |
| `formation-store` | Persistence | — | `cw-base`, `cw-fs`, `cw-sqlite` | [formation-store](docs/architecture/formation-store.md) |
