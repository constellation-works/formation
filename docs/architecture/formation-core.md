---
type: architecture
summary: Application workflows, domain rules, composition and shared runtime in formation-core.
created_date: 2026-12-08
updated_date: 2026-12-10
---

# formation-core

## What it owns

`formation-core` owns Formation apps and their shared runtime and may import `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2` and `thiserror`.

It implements all command workflows, pure subject rules, process-environment composition, and the shared runtime guard that records audit outcomes. See the [Formation overview](../design/0-formation/1_overview.md), [roster](../design/roster/1_overview.md), [admiral-seat](../design/admiral-seat/1_overview.md), [delegated-authority](../design/delegated-authority/1_overview.md), [shift-messaging](../design/shift-messaging/1_overview.md), [watch](../design/watch/1_overview.md), and [setup](../design/setup/1_overview.md) design docs for intent.

## Main modules

| Unit | Ownership and allowed imports |
| --- | --- |
| `app/` | Owns Formation application entry points and may import `composition`, `runtime`, `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2` and `thiserror`. |
| `composition.rs` | Owns the process environment captured once and composed per invocation and may import `formation-store`, `cw-base`, `thiserror`, `serde` and `serde_json`. |
| `runtime/` | Owns the shared execution context for offline and room commands and may import `composition`, `formation-store`, `cw-base`, `time` and `tracing`. |

```
app/
composition.rs
runtime/
```

- `app/`: Subject modules (`card`, `grant`, `hook`, `init`, `mail`, `request`, `roster`, `status`, `update`, `watch`) plus `wake.rs` for shared wake claims. Each app keeps its command and outcome types with its workflow; subjects with pure rules put them in `rule.rs`.
- `composition.rs`: `Env` snapshot and per-invocation room, seat, session, home, and provider-directory resolution; the sole core module allowed to read process environment variables.
- `runtime/`: `Ctx`, `exec`, `AuditAction`, `reserve_envelope_id`, and `presence::held` supplying uniform room opening, clocks, and audit recording.

## Dependencies

- **Workspace crates:** `formation-store` (see [ARCHITECTURE.md](../../ARCHITECTURE.md)).
- **Shared kit:** `cw-base` (`cw-testkit` in dev-dependencies only).
- **External crates:** `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror`.
- **Internal boundaries:** enforced by [the dependency gate](../../scripts/check-dependency-direction.sh) — `runtime/` never imports `app/`; every app enters through `runtime::exec`; `rule.rs` modules stay pure functions without `Store`, `Snapshot`, `Tx`, `runtime/`, or `composition.rs`; and core accesses records exclusively via `Snapshot` and `Tx` handles, never naming `formation_store::repository`.

## Entry points

- `Env::from_process` and `Env` builders in `composition.rs`, re-exported from `lib.rs` alongside `cw_base::Error`, `cw_base::Kind`, and `app::roster::Summary`.
- Public `exec` functions per subject app in `app/`: `app::card::exec`, `app::grant::exec`, `app::hook::exec`, `app::init::exec`, `app::mail::exec`, `app::request::exec`, `app::roster::exec`, `app::status::exec`, `app::update::exec`, and `app::watch::{exec, check::exec, reader::exec, set::exec}`, plus `app::init::installed_providers`.
