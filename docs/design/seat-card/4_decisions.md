---
title: Formation — Seat card decisions
owner: advisor
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: seat-card
doc_role: decisions
type: design
summary: Standing design decisions for room-stored seat cards, live assembly, roster v3 room context, write guards and explicit card fetch over hook delivery.
tags: [seat-card]
paths: ["crates/formation-store/src/**", "crates/formation-core/src/app/**", "crates/formation/src/**"]
related_features: [role-reference, roster, delegated-authority, rule-catalog, seat-folder, seat-home, shift-messaging]
related_artifacts: []
---

# Formation — Seat card decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

## Store only chief-written lines and compute room state live

**Recorded:** 2026-12 · draft design
**Principles:** `CP-3` and `CP-6` over `CP-4`: one source of truth per fact avoids stale copies even though `card show` must query roster, routes, seats, grants and rules together.

### Context

A seat card mixes shift-wide facts the room already tracks (roster fields, routes, grants, rule counts) with chief-written context (`title`, `unit`, `attention`, `handoff`, `order`). Storing a rendered snapshot of the full card would be simpler to implement, but it would go stale whenever a grant, rule, roster record or parent session changed.

### Decision

`seat_card` stores only the chief-written lines and revision metadata. `formation card show` resolves roster, routes, parent/peer session ids, effective `settles`, active `rules` count and room context live inside one read-only snapshot.

### Consequences

- Grant changes, rule loads, roster re-applies and parent joins appear immediately on the next `card show` with no card rewrite.
- `card show` cannot display a card unless a roster is applied to the room (`no_roster`).
- Cost: `card show` couples to the roster, grant, rule and seat repositories and requires persisting `routes` plus roster v3 metadata (`crew`, `skill`, `house_rules`, `workspaces`) so every live line has an authoritative store column.

## Fetch cards explicitly with `card show` instead of hook or `mail join` delivery

**Recorded:** 2026-12 · draft design
**Principles:** `CP-5` and `CP-7` over convenience: do not rely on unqualified host hooks or overload `mail join` to save one shell call on turn 1.

### Context

An operator-started session needs its full card on turn 1 from a seat name and room. Three delivery mechanisms were considered: injecting the card from `formation hook`, returning/writing it from `formation mail join`, or having the session run `formation card show <seat> --room <room>`.

### Decision

Sessions obtain their card explicitly via the read-only command `formation card show <seat> --room <room>` (and chief-started sessions may receive its rendered output directly in the opening message). Hooks continue to deliver mail only, and `mail join` continues to bind mailboxes and create `seat_dir` without writing files inside it.

### Consequences

- Works identically on Claude, Codex, Antigravity and headless hosts with zero hook changes, zero Codex re-trust prompts and no dependency on Antigravity Trial 10.
- Preserves the [seat-folder](../seat-folder/2_design.md) invariant that Formation never writes inside `<seat_dir>/`.
- Cost: an operator-started session spends one shell tool call on turn 1 to fetch its card before reading its role file.

## Carry room paths, workspace metadata and crew in roster version 3

**Recorded:** 2026-12 · draft design
**Code anchors:** `crates/formation-store/src/contract/roster.rs::Roster`, `crates/formation-store/src/repository/roster.rs::RosterSeats::replace`
**Principles:** `CP-3` over `CP-7`: keeping shift-wide paths and workspace details in the roster file avoids a separate room-context setup command at start while respecting released v2 wire compatibility (`STD-03@3 §R24`).

### Context

`skill`, `house_rules`, workspace `selector`/`repo`/`base` and per-seat `crew` are shift-wide facts needed to print complete seat cards live, and `v0.3.0` already shipped roster version 2 with `#[serde(deny_unknown_fields)]`. Adding a new command (`room context set`) would split shift setup across two files and two commands.

### Decision

Introduce additive roster version 3 with optional `skill`, `house_rules`, `workspaces` and per-seat `crew`, and persist `routes` in `roster_route` for both v2 and v3 applies. Keep v1 and v2 accepted unchanged.

### Consequences

- Shift start stays one roster file and one `formation roster apply` call, and every seat in a workspace inherits `selector`, `repo` and `base` automatically.
- Existing v1 and v2 rosters remain valid without migration (`STD-03@3 §R24`).
- Cost: bumping the roster wire version requires documenting v3 in `roster.md` and `start.md`, and rooms that still apply a v2 roster get minimal `workspace:` / `record:` lines and no `skill:` line on `card show`.

## Guard `card set` by roster role or parent without claiming a security boundary

**Recorded:** 2026-12 · draft design
**Principles:** `CP-1` and `CP-9`: state the real host limit honestly (`STD-05@1 §R1, §R5`) while preventing accidental self- or peer-overwrites.

### Context

On a single-user host every session runs under the operator's OS account, so Formation cannot cryptographically prove caller identity. Allowing any joined seat to overwrite any card invites accidental drift; pretending a CLI check prevents impersonation would be dishonest.

### Decision

`card set <seat>` is permitted only for a terminal admiral caller, a joined `chief`, or `<seat>`'s joined `reports_to` parent in the applied roster. Every write records `updated_by`, `updated_at`, `revision` and an audit entry, and replacing a joined seat's card sends one notice envelope. The guard is documented as an ownership check and accident guard, not a security boundary.

### Consequences

- Captains can file cards for their own unit seats without routing through the chief, while subordinates and peers are refused (`not_authorized`).
- Unexpected card replacements leave both an audit record and a mail-log notice.
- Cost: a session that deliberately passes `--as 0-chief` or clears its session variables in a terminal can still bypass the check, so cards must never become a source of authority.

## Task References

No public issue or pull request is cited.
