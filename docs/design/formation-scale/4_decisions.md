---
title: Formation — Scaling chiefs, advisors and model-agnostic roles decisions
owner: advisor
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: formation-scale
doc_role: decisions
type: design
summary: Standing design decisions for single-room multi-chief shifts, command-span grant scoping, flat-before-hierarchical chief scaling, blind advisor rounds and model-agnostic roles.
tags: [formation-scale]
paths: ["crates/formation-core/src/app/**", "plugin/skills/formation/**"]
related_features: [0-formation, roster, delegated-authority, rule-catalog, role-reference, watch]
related_artifacts: []
---

# Formation — Scaling chiefs, advisors and model-agnostic roles decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

## Keep one Formation room across multiple chief groups until single-room limits are measured

**Recorded:** 2026-12 · draft design
**Code anchors:** `crates/formation-core/src/app/request/rule.rs::holder`, `crates/formation-core/src/app/mail/send.rs::only_the_chief`
**Principles:** `CP-2` and `CP-4` over premature partitioning: reuse existing in-room mail, status, catalog and request routing rather than building cross-room transport before a two-chief trial shows contention.

### Context

Splitting captains across multiple chiefs raises a choice: put all groups in one Formation room (segmented by `reports_to`), or create one room per group. Per-group rooms isolate watch readers and close markers automatically, but Formation has no cross-room mail, cross-room request routing or multi-room `status` aggregation.

### Decision

A multi-chief shift shares one Formation room, one applied roster, one house catalog load and one Scribe group. Groups are defined by each captain's `reports_to` chief, and group close pauses only that group's watches without closing the room until the full shift ends.

### Consequences

- Cross-group chief mail, `formation status`, `formation request list --waiting admiral` and `formation house load` work across all groups immediately with no new transport layer.
- Requires closing three single-chief assumptions in `formation-core` (`scope_workspace`, `only_the_chief`, `request::carry`).
- Cost: one coordinating chief must serialize `roster.json` edits (whole-roster `roster apply`), and a single `formation watch run` reader serves the entire room until measured load justifies sharded watch leases or per-group rooms.

## Scope a group chief's rank grants to its command span

**Recorded:** 2026-12 · draft design
**Code anchors:** `crates/formation-core/src/app/grant/rule.rs::scope_workspace`
**Principles:** `CP-1` and `CP-3`: authority should match command responsibility rather than letting one group's chief settle decisions for another group's workspaces.

### Context

`grant/rule.rs::scope_workspace` currently returns `None` (`all` workspaces) for every seat with `role == "chief"`. In a single-chief room that is exact, because the sole chief commands every workspace. In a multi-chief room it would let Group 1's chief settle a request targeting Group 2 or `workspace: all`.

### Decision

A chief's rank-level `all` grants cover only its **command span** — the transitive set of workspaces owned by captains reporting to it. A sole chief or an upper chief above all group chiefs retains full-room (`all`) reach; a group chief cannot settle another group's workspace or a shift-wide `all` request unless an explicit seat/workspace grant names it.

### Consequences

- Cross-group or shift-wide decisions in flat mode automatically escalate to the operator (or to the upper `0-chief` in hierarchical mode) instead of being settled by one group chief alone.
- Single-chief shifts behave identically to today.
- Cost: `grant::rule::effective_for_seat` and `binding::seat_rules` must compute each chief's subordinate workspace set from the applied roster rather than treating `role == "chief"` as a constant wildcard.

## Start multi-chief shifts flat and add an upper chief only when reading load demands it

**Recorded:** 2026-12 · draft design
**Principles:** `CP-2` and `CP-4`: avoid paying for an extra chief tier, latency hop and summarization layer before operator reading load justifies it.

### Context

Two topologies can organize multiple chiefs: flat peer chiefs (`<grp>-0-chief`, `reports_to: null`) all talking to the operator, or a hierarchy (`0-chief` above `<grp>-1-chief` seats). Adding an upper chief immediately adds another high-cost session and an extra relay hop; refusing an upper tier forever breaks down when there are 6–10 groups.

### Decision

Use flat peer chiefs for 2–4 groups and add an optional top-level `0-chief` (holding no direct captains) only when peer-chief count overloads the operator. Restrict `mail send admiral` to top-level chiefs (`reports_to: null`).

### Consequences

- Small multi-chief shifts pay zero extra coordination-tier overhead while still splitting captain fan-out.
- Scaling to dozens of captains uses the `upper-chief` path already tested in `request_routing_golden` without changing the roster schema.
- Cost: flat mode cannot auto-settle shift-wide `workspace: all` requests below the operator and requires designating one peer chief to serialize `roster.json` updates.

## Keep roles model-agnostic and treat all model tables as non-binding examples

**Recorded:** 2026-12 · draft design
**Principles:** `CP-1` (decide free of favour to any model) and `CP-7` (separate role duty from host/model mechanics).

### Context

`assets/units.yaml`, `provider-claude.md`, `provider-codex.md` and the operator's house file previously encoded model names as role rules (including fixing sentry to one model, inferring sergeant from a model name in a duo, and assigning all design work to one model family). That blocked multi-model blind advisor rounds and broke whenever new models or providers were used.

### Decision

No role is bound to any model or effort. Every model table in `units.yaml` and provider references becomes a non-binding example; the chief resolves omitted models via operator order → house suggestions → host inheritance/example, and always records actual model/effort in `roster.json` and matching `crew` on tracker records. Platform launch limits (such as Claude Desktop parent clamping) are documented factually as host constraints, never as role rules.

### Consequences

- Any model on Claude, Codex, Antigravity or a headless runner can fill any role without fighting skill rules or workarounds.
- Duo lineups are disambiguated by explicit role name rather than by model name.
- Cost: orders that omit models rely on house suggestions or host inheritance instead of one universal built-in default, and the operator must separately retire the legacy model-rule lines in the umbrella house file (`DM-01.md`).

## Task References

No public issue or pull request is cited.
