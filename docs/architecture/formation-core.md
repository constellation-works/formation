---
type: architecture
summary: Application workflows, domain rules, composition and shared runtime in formation-core.
reader: a contributor adding or changing a subject workflow, domain rule, environment lookup or runtime check
question: what does formation-core own, how are its apps and runtime structured, and what are its public entry points?
created_date: 2026-12-08
updated_date: 2026-12-31
---

# formation-core

`formation-core` owns Formation's subject workflows and pure rules in `app/`, process-environment resolution in `composition.rs`, and the shared execution and audit chokepoint in `runtime/`, exposing `Env` and an `exec` boundary for each app.

## What it owns

`formation-core` owns Formation apps and their shared runtime and may import `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror` and `toml`.

It implements every command workflow, pure subject rule, environment lookup and the shared runtime guard that records audit outcomes. See the [Formation overview](../design/0-formation/1_overview.md), [roster](../design/_archived/roster/1_overview.md), [admiral-seat](../design/_archived/admiral-seat/1_overview.md), [delegated-authority](../design/delegated-authority/1_overview.md), [rule-catalog](../design/rule-catalog/1_overview.md), [seat-card](../design/_archived/seat-card/1_overview.md), [shift-messaging](../design/shift-messaging/1_overview.md), [watch](../design/watch/1_overview.md) and [setup](../design/setup/1_overview.md) designs for intent.

## Main modules

| Unit | Ownership and allowed imports |
| --- | --- |
| `app/` | Owns Formation application entry points and may import `composition`, `runtime`, `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror` and `toml`. |
| `composition.rs` | Owns the process environment captured once and composed per invocation and may import `formation-store`, `cw-base`, `thiserror`, `serde` and `serde_json`. |
| `runtime/` | Owns the shared execution context, mailbox presence and the legacy-target write refusal and may import `composition`, `formation-store`, `cw-base`, `time`, `tracing` and `serde`. |

```
app/
composition.rs
runtime/
```

### Subject applications

Each subject under `app/` keeps its command and outcome types beside its workflow. Subjects with pure validation or routing rules isolate them in `rule.rs`. Operators supply organization-specific policy externally in TOML or JSON house catalogs; `app/grant/` validates and applies those catalogs generically.

| Module | Owns |
| --- | --- |
| `app/artifact.rs` | Internal publication of shift evidence for `duty report`, `duty handoff`, `group handoff` and `group close`: checks local source paths, derives operation ids, and saves or stages bytes at a group revision under the verified seat's attribution |
| `app/duty/` | Offline reading and validation of the operator's duty file in the Formation home (`file.rs`: the global and rank tables, three phases, additive composition, reading `formation_store::contract::roster::Rank` directly) and the exact text and SHA-256 digest a group pins. `assigned.rs` checks occupant generations via `runtime::holds_session`, independent verification and stored evidence for phase events, without importing `app/roster/` |
| `app/grant/` | Grants, withholds and reach over borrowed roster workspaces. House catalogs (`house.rs`) and rule evaluation (`rule.rs`) share this owner because both determine effective grant authority |
| `app/group/` | Group lifecycle, staffing (`staffing.rs`), predecessor lookup, host pickup (`pickup.rs`), handoff (`handoff.rs`), verified and plain close (`close.rs`, `close/`), offline plan checks and read-only group views (`read.rs`) |
| `app/hook.rs` | Mail delivery into client **hooks** (Claude Code, Codex and Antigravity callbacks), including generation-fenced Claude waiter leases across indexed `formation.sqlite3` session routes |
| `app/init/` | Offline installation, removal and reconciliation of the embedded skill, provider hooks and the init receipt |
| `app/mail/` | Group join (including optional linked Scribe membership after commit) and leave for each **seat** (participant), the `who` workflow and recipient reach lookup, send, inbox polling, sent history, log, threads and acknowledgements |
| `app/platoon/` | Offline plan decoding, validation and expansion (`plan.rs`) and the shared rank and unit definitions (`catalog.rs`). Roster re-exports their public items so existing Rust paths use the same definitions |
| `app/rank/` | Offline rank list and show over the platoon catalog. Existing Rust roster commands use the same lookups within their own dispatch |
| `app/redact.rs` | Applies the shared durability redactor (`formation_store::contract::redaction::RedactedText`) with the secret values captured in `Env` to descriptive fields before persistence |
| `app/request/` | Opening, advising, passing, settling, reopening, carrying and listing delegated-authority requests. Known workspaces and settlement membership read the store's borrowed `RosterSeat` workspace view; routing policy stays here |
| `app/roster/` | Seat operations, briefs, shared lifecycle/start/snapshot helpers and legacy reads. Grant and request use `keeper.rs` to check the general or opening colonel for house loads, grant revocation and carry-over |
| `app/seat_view.rs` | Completes roster add, show and update from one snapshot. Combines roster data with effective grants and active rule counts for group and legacy briefs. Keeps one runtime dispatch and audit path. |
| `app/status/` | Read-only single-snapshot overview combining roster, inbox, requests, watch state and recent mail |
| `app/unit/` | Unit definitions (`ListUnits`, `ShowUnit`), deployed-unit reads and legacy derivation (`deployed.rs`), platoon/squad creation and retirement (`retire.rs`, `pickup.rs`), company moves (`company.rs`), mode handoffs (`mode.rs`) and plan-to-unit sync (`sync.rs`) |
| `app/update/` | Release version selection, executable ownership checks, in-process SHA-256 verification and post-update `init` |
| `app/watch/` | **Watch** (timed probe) set management (`set`), one-shot checks (`check`), leased reader (`reader`) and blocking wait |
| `app/wake.rs` | Shared best-effort Codex wake claim called after committing new mail |

### Application import order

Each level may import earlier levels. Subjects on the same level stay independent.

1. `artifact`, `platoon`, `redact` and `wake`
2. `duty` and `rank`
3. `roster`
4. `grant`, `mail` and `unit`
5. `group`, `request`, `watch` and `seat_view`
6. `hook` and `status`
7. `init`
8. `update`

Grant reads roster policy. Roster supplies seat data without calling grant or
the view that combines them. Hook, grant and update share the hidden-character
predicate in `runtime/mod.rs`. Update uses init for provider configuration
and must not import the hook app directly.

### Composition

`composition.rs` captures the process environment once in `Env::from_process` and resolves per-invocation groups, closed legacy rooms, seats, provider session ids, indexed session routes, Formation home, provider directories and `PATH` lookups. It is the sole non-test core module allowed by `clippy.toml` to read process environment variables.

### Shared runtime

`runtime/` supplies the uniform execution boundary (`App` trait, `RoomAccess`, `Ctx` and `exec`), UTC clock, audit helpers (`AuditAction`, fail-open `AuditGuard` for home-database groups only, on the existing-group and join paths that carry a `HomeStore` and `GroupId` — legacy rooms are read-only and are never guarded — and transactional `record_delivery` and `record_group_transaction` with its `AuditCaller`, which append through the caller's home-database `GroupTx` and likewise never apply to legacy rooms), envelope id reservation (`reserve_envelope_id`) and shared occupant eligibility (`holds_session`, in `occupant.rs`) and the legacy-target write refusal (`legacy_read_only`), which an app returns when a write meets a legacy target so no app needs another app's diagnostic.

`runtime/occupant.rs` also words the refusal for a retired seat named with `--as` (`retired_seat_refusal`), so no app offers it `mail join`.

`runtime/presence.rs` owns the shared presence window (`held`), last-seen formatting and projection of mailbox records into `SeatStatus`. Roster uses the projection for its group and legacy views and applies its presentation rules there. Mail combines the projection with recipient reach in `who` and re-exports `SeatStatus` at `app::mail::SeatStatus` for compatibility.

## Dependencies

| Kind | Crates |
| --- | --- |
| Workspace | `formation-store` (see [ARCHITECTURE.md](../../ARCHITECTURE.md)) |
| Shared kit | `cw-base` (`cw-testkit` in dev-dependencies only) |
| External | `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror`, `toml` |

### Internal boundaries

[The Rust dependency test](../../crates/formation/tests/dependency_direction.rs) checks runtime direction, the application import order, store access, imports in pure rules and direct calls to `Runtime::start`. [The shell script](../../scripts/check-dependency-direction.sh) checks crate edges, layout, forwarding to `runtime::exec` and forbidden type names. Clippy enforces the environment and file boundaries.

| Boundary | Rule |
| --- | --- |
| Runtime direction | `runtime/` never imports `app/` |
| Platoon policy | Plan and catalog use only pure policy and record shapes. They have no command entry point and cannot import rank, roster, unit or group commands |
| Duty direction | `app/duty/` never imports `app/roster/` |
| Roster direction | Roster never imports mail, grant or seat_view. The [application import order](#application-import-order) keeps the view above both readers |
| Grant direction | Grant may read roster and never imports mail or hook |
| Single chokepoint | Every app's `exec` forwards to `runtime::exec`; apps never start the runtime or `AuditGuard` directly |
| Pure rules | `rule.rs` modules stay pure functions without `HomeStore`, `HomeSnapshot`, `HomeTx`, `GroupSnapshot`, `GroupTx`, `Store`, `Snapshot`, `runtime/` or `composition.rs` |
| Store access | Core reaches storage through `HomeStore`, `HomeSnapshot`, `HomeTx`, `GroupSnapshot`, `GroupTx`, read-only legacy `Store` and `Snapshot`, and `formation_store::scaffold`, never naming `formation_store::repository` |
| No grab-bag app | `app/` has no `common`, `shared` or `util` module; shared code moves to a lower app or `runtime/` |

## Entry points

Root exports and environment builders:

| Item | Location | Purpose |
| --- | --- | --- |
| `Env::from_process`, builders (`with_terminal`, `with_home`, `with_mail_options`, `scribe_join`) and `sets_a_room` | `composition.rs` (re-exported in `lib.rs`) | Captures process inputs, applies CLI flags, a home override or Scribe seat discovery, and reports deprecated `FORMATION_ROOM` presence |
| `Error`, `Kind` | `lib.rs` | Re-exports `cw_base::Error` and `cw_base::Kind` for the CLI |
| `app::init::installed_providers` | `app/init/mod.rs` | Reads previously installed providers from an init receipt |

Public `exec` entry points per subject app:

| App | Public `exec` functions |
| --- | --- |
| `duty` | `app::duty::exec` |
| `grant` | `app::grant::exec` |
| `group` | `app::group::exec` |
| `hook` | `app::hook::exec` |
| `init` | `app::init::exec`, `app::init::uninstall::exec` |
| `mail` | `app::mail::exec` |
| `request` | `app::request::exec` |
| `rank` | `app::rank::exec` |
| `roster` | `app::roster::exec` |
| `status` | `app::status::exec` |
| `unit` | `app::unit::exec` |
| `update` | `app::update::exec` |
| `watch` | `app::watch::exec`, `app::watch::check::exec`, `app::watch::reader::exec`, `app::watch::set::exec` |
