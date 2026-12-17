---
type: architecture
summary: Application workflows, domain rules, composition and shared runtime in formation-core.
reader: a contributor adding or changing a subject workflow, domain rule, environment lookup or runtime check
question: what does formation-core own, how are its apps and runtime structured, and what are its public entry points?
created_date: 2026-12-08
updated_date: 2026-12-16
---

# formation-core

`formation-core` owns Formation's subject workflows and pure rules in `app/`, process-environment resolution in `composition.rs`, and the shared execution and audit chokepoint in `runtime/`, exposing `Env` and one `exec` boundary per subject.

## What it owns

`formation-core` owns Formation apps and their shared runtime and may import `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror` and `toml`.

It implements every command workflow, pure subject rule, environment lookup and the shared runtime guard that records audit outcomes. See the [Formation overview](../design/0-formation/1_overview.md), [roster](../design/roster/1_overview.md), [admiral-seat](../design/admiral-seat/1_overview.md), [delegated-authority](../design/delegated-authority/1_overview.md), [rule-catalog](../design/rule-catalog/1_overview.md), [seat-card](../design/seat-card/1_overview.md), [shift-messaging](../design/shift-messaging/1_overview.md), [watch](../design/watch/1_overview.md) and [setup](../design/setup/1_overview.md) designs for intent.

## Main modules

| Unit | Ownership and allowed imports |
| --- | --- |
| `app/` | Owns Formation application entry points and may import `composition`, `runtime`, `formation-store`, `cw-base`, `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror` and `toml`. |
| `composition.rs` | Owns the process environment captured once and composed per invocation and may import `formation-store`, `cw-base`, `thiserror`, `serde` and `serde_json`. |
| `runtime/` | Owns the shared execution context for offline and room commands and may import `composition`, `formation-store`, `cw-base`, `time` and `tracing`. |

```
app/
composition.rs
runtime/
```

### Seat procedures

Join opens startup in the binding transaction. A replacement gets a new incarnation.
Status and cards resolve the current catalog against all declared workspaces.
The latest attempt for each exact obligation determines progress. A self-report satisfies
only a report requirement. A peer must use a different bound session and seat.
The trusted runtime supplies a `ReaderRegistry` that authorizes the configured reader
for the room and target and performs a fresh scoped read outside the write transaction.
The app checks the binding and plan again before appending the result.

House load combines procedure changes with existing grant notices in one transaction.
Retired evidence stays readable. Reintroducing an old key records a stale result.
Startup readiness can change until room close. A refused close leaves shutdown open.
A successful close pins both phases and saves any incomplete handoff with the room stamp.
The handoff names each pending duty by seat, workspace and step; the close transaction
fills its occupant, revision and status from the plan and refuses an omitted, unknown or
repeated item.

`app::procedure::run` serves the CLI: `List` and `Show` read a strict snapshot and never
write. `Submit` resolves a named step to the one open duty of the current occupant, then
records through the same exact-target checks. This build supplies no registered reader, so
a reader request is refused; `run_with` takes an explicit registry.

### Subject applications

Each subject under `app/` keeps its command and outcome types beside its workflow. Subjects with pure validation or routing rules isolate them in `rule.rs`. Operators supply organization-specific policy externally in TOML or JSON house catalogs; `app/grant/` validates and applies those catalogs generically.

| Module | Owns |
| --- | --- |
| `app/card/` | **Seat-card** (per-seat summary) filing and reading, with pure parsing rules in `rule.rs` |
| `app/grant/` | Authority grants, withholds, house catalogs (`house` commands) and room rules (`rule` commands), with pure rules in `rule.rs`. Reach collects the store's borrowed `RosterSeat` workspace view into sorted sets |
| `app/hook.rs` | Mail delivery into client **hooks** (Claude Code, Codex and Antigravity callbacks), including Claude waiter leases |
| `app/init/` | Offline installation and reconciliation of the embedded skill, provider hooks and the init receipt |
| `app/mail/` | **Room** (local mailbox) join for each **seat** (participant), **presence** (`who`), send, inbox polling, sent history, log, threads and acknowledgements |
| `app/procedure/` | Resolves startup and close obligations from roster assignments, checks session evidence and reader observations, reconciles reloads and gates close |
| `app/request/` | Opening, advising, passing, settling, reopening, carrying and listing delegated-authority requests. Known workspaces and settlement membership read the store's borrowed `RosterSeat` workspace view; routing policy stays here |
| `app/roster/` | Offline **roster** (planned seat list) validation (`check`), applying rosters, room views, room listing and closing rooms, and **room authority** (`keeper.rs`: the admiral or the room's opening chief), which `app/grant/` and `app/request/` call for house loads, grant revocation and carry-over |
| `app/status/` | Read-only single-snapshot overview combining roster, inbox, requests, watch state and recent mail |
| `app/update/` | Release version selection, executable ownership checks, in-process SHA-256 verification and post-update `init` |
| `app/watch/` | **Watch** (timed probe) set management (`set`), one-shot checks (`check`), leased reader (`reader`) and blocking wait |
| `app/wake.rs` | Shared best-effort Codex wake claim called after committing new mail |

### Composition

`composition.rs` captures the process environment once in `Env::from_process` and resolves per-invocation rooms, seats, provider session ids, Formation home, provider directories and `PATH` lookups. It is the sole non-test core module allowed by `clippy.toml` to read process environment variables.

### Shared runtime

`runtime/` supplies the uniform execution boundary (`App` trait, `RoomAccess`, `Ctx` and `exec`), UTC clock, audit helpers (`AuditAction`, fail-open `AuditGuard`, transactional `record_delivery` and `record_transaction`), envelope id reservation (`reserve_envelope_id`) and the shared presence window (`held`).

## Dependencies

| Kind | Crates |
| --- | --- |
| Workspace | `formation-store` (see [ARCHITECTURE.md](../../ARCHITECTURE.md)) |
| Shared kit | `cw-base` (`cw-testkit` in dev-dependencies only) |
| External | `time`, `tracing`, `serde`, `serde_json`, `sha2`, `thiserror`, `toml` |

### Internal boundaries

[The dependency gate](../../scripts/check-dependency-direction.sh) and `clippy.toml` enforce five boundaries inside `formation-core`:

| Boundary | Rule |
| --- | --- |
| Runtime direction | `runtime/` never imports `app/` |
| Single chokepoint | Every app's `exec` forwards to `runtime::exec`; apps never start the runtime or `AuditGuard` directly |
| Pure rules | `rule.rs` modules stay pure functions without `Store`, `Snapshot`, `Tx`, `runtime/` or `composition.rs` |
| Store access | Core reaches storage through `Store`, `Snapshot`, `Tx` and `formation_store::scaffold`, never naming `formation_store::repository` |
| No grab-bag app | `app/` has no `common`, `shared` or `util` module; shared code moves to a lower app or `runtime/` |

## Entry points

Root exports and environment builders:

| Item | Location | Purpose |
| --- | --- | --- |
| `Env::from_process` and builders (`with_terminal`, `with_mail_options`, `scribe_join`) | `composition.rs` (re-exported in `lib.rs`) | Captures process inputs and applies CLI flags or Scribe seat discovery |
| `Error`, `Kind`, `Summary` | `lib.rs` | Re-exports `cw_base::Error`, `cw_base::Kind` and `app::roster::Summary` for the CLI |
| `app::init::installed_providers` | `app/init/mod.rs` | Reads previously installed providers from an init receipt |

Public `exec` entry points per subject app:

| App | Public `exec` functions |
| --- | --- |
| `card` | `app::card::exec` |
| `grant` | `app::grant::exec` |
| `hook` | `app::hook::exec` |
| `init` | `app::init::exec` |
| `mail` | `app::mail::exec` |
| `procedure` | `app::procedure::exec`, `app::procedure::run`, `app::procedure::run_with` |
| `request` | `app::request::exec` |
| `roster` | `app::roster::exec` |
| `status` | `app::status::exec` |
| `update` | `app::update::exec` |
| `watch` | `app::watch::exec`, `app::watch::check::exec`, `app::watch::reader::exec`, `app::watch::set::exec` |
