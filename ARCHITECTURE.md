---
type: architecture
summary: Crate layering, the component dependency table and links to Formation's architecture pages.
created_date: 2026-11-24
updated_date: 2026-12-09
---

# Formation architecture

Formation follows the app layout in the [Constellation Rust CLI template](https://github.com/constellation-works/rust-cli-template/tree/e67dfde). The workspace pins the shared kit crates to one satellites revision. See the [architecture overview](docs/architecture/README.md) for the end-to-end message flow and the component pages linked below for per-crate module maps (STD-09 R21, R23).

[The dependency gate](scripts/check-dependency-direction.sh) enforces every crate edge and internal module boundary below. [The architecture-map gate](scripts/check-architecture-map.sh) verifies the unit map and `//!` import sentences on each component page (STD-02 R43).

## Layering rules

Formation is organized into three layers whose dependencies point strictly downward: **Surface** (`formation`) -> **Application** (`formation-core`) -> **Persistence** (`formation-store`).

- **Surface** parses CLI arguments, translates them into typed app commands, runs host subprocess ports, and owns stdout, stderr, terminal probing, and diagnostic rendering through `cw-cli` and `cw-app`. It never opens a store or database.
- **Application** owns subject workflows, pure rules, process-environment composition, and the shared execution runtime (`runtime::exec`). It reaches storage only through `Store` snapshots and transactions, never files or SQLite directly.
- **Persistence** owns record contracts, SQLite schema and transactions (`cw-sqlite`), private session pointers (`cw-fs`), and host scaffold installation. Callers never receive a database connection. Session pointer locks are always taken before the room database's write lock (STD-03 §R3).
- **Workspace invariants:** no crate opens a network socket (`std::net`); `cw-testkit` is dev-only; `formation-store` and `formation-core` never depend on surface, terminal, or process-management crates; and new code goes in the lowest unit whose STD-02 §R43 sentence covers it without adding an upward import.
- **Adding a command:** add arguments and output mapping in the CLI, a command, outcome, and flow under the owning core app, and record operations in the appropriate store repository; see [Development gates](docs/development.md).

## Component dependencies

Every production edge in this table is enforced by [the dependency gate](scripts/check-dependency-direction.sh). For dev-dependencies, the gate restricts each crate's `cw-*` kit dependencies to its allowed kit crates plus `cw-testkit`. It also bars Rust code outside `formation-store`—including tests—from naming `rusqlite` or `cw_sqlite`. Other non-kit dev-dependency edges are free: for example, `formation` integration tests build room state through `formation-store`, an edge that never reaches the binary.

| Component | Layer | Workspace dependencies | Kit dependencies | Architecture page |
| --- | --- | --- | --- | --- |
| `formation` | Surface | `formation-core` | `cw-app`, `cw-cli` | [formation](docs/architecture/formation.md) |
| `formation-core` | Application | `formation-store` | `cw-base` | [formation-core](docs/architecture/formation-core.md) |
| `formation-store` | Persistence | — | `cw-base`, `cw-fs`, `cw-sqlite` | [formation-store](docs/architecture/formation-store.md) |
