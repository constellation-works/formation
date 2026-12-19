---
title: Seat procedures — Design
owner: codex
created_date: 2026-12-13
updated_date: 2026-12-19
status: Deprecated
feature: seat-procedures
doc_role: design
type: design
summary: Catalog, resolution, evidence, reload and close contracts for seat procedures; the core and CLI are built, with house-specific readers remaining external.
tags: [seat-procedures]
paths: []
related_features: [roster, rule-catalog, delegated-authority]
related_artifacts: []
---

# Seat procedures — Design

The core and CLI are built. This contract extends the [house catalog](../../rule-catalog/2_design.md), [roster](../../roster/1_overview.md), and existing authority and close flows. Catalog version 3 decodes and persists, plans resolve for every rostered seat, evidence is verified and recorded through the core and `formation procedure report`/`verify` commands, reload keeps retired history, and startup readiness and clean close are gated. `formation roster close` records an incomplete-close handoff with its `--handoff-owner`, `--handoff-reason`, `--unresolved`, and `--next-action` flags. House-specific readers remain external. The operator approved the high-level direction on 2026-12-13; this detailed document remains Draft for review.

Procedure commands and `roster close` accept a trailing room name or path after existing
positional operands, or `--room NAME|PATH`; the two forms cannot be combined.

## 1. Catalog and validation

Version 3 extends the existing JSON house catalog without changing grants, withholds, subjects or rules. Versions 1 and 2 remain accepted with their existing semantics. Omitted `procedure_steps` and `procedures` mean no procedure obligations and preserve existing behavior. The following illustrates the version 3 additions, not a built-in house policy:

```json
{
  "version": 3,
  "procedure_steps": [
    {"id": "inspect-workspace", "instructions": "Inspect the assigned workspace.", "evidence": "independent_reader", "reader": "workspace-health"},
    {"id": "handoff", "instructions": "Record the remaining work.", "evidence": "self_report"}
  ],
  "procedures": [
    {"role": "captain", "phase": "start", "scope": "assigned_workspaces", "steps": ["inspect-workspace"]},
    {"role": "chief", "phase": "close", "scope": "seat", "steps": ["handoff"]}
  ]
}
```

`procedure_steps` is an ordered list of shared definitions. Each has a unique stable `id`, nonempty human-readable `instructions`, and `evidence` of `self_report`, `independent_reader`, or `peer_review`. An independent reader is named by a registered reader identifier, not code from the catalog; a peer review requires a named reviewer at submission. Catalog data must never contain arbitrary shell commands or executable scripts. Instructions are directions to people or agents, not commands for Formation to execute. Reader registration and authorization are owned by the runtime, outside catalog data.

Each procedure selects a known roster role, a `start` or `close` phase, `seat` or `assigned_workspaces` scope, and an ordered, nonempty list of step IDs. A role and phase may have multiple procedures, in catalog order; IDs within a procedure retain their listed order. Reject duplicate definitions, unknown roles or references, duplicate resulting obligations, invalid scopes, evidence kinds, reader IDs or malformed fields. Validate the entire catalog, including the existing grants and rules, before applying any part. A step ID is never reassigned to a different purpose; semantic changes get a new immutable step revision, including changes to instructions, evidence kind or reader. Persist the exact version and normalized definition behind each revision. No procedure changes a grant or grants authority.

## 2. Resolution and lifecycle

Resolve a plan for **every rostered seat**, whether joined, absent, or replaced. `seat` scope produces one obligation with a distinguished null workspace; `assigned_workspaces` produces one per explicitly assigned workspace, in roster order. A roster entry may use the existing `workspace` and an explicit `workspaces` list: when both occur, the ordered, deduplicated union is the assignment, with `workspace` first. Validate names and reject an empty or malformed list. Do not infer assignments from active seats, reachable workspaces, or successful reads. An assigned-workspaces procedure with no assignments is blocked with an explicit missing-assignment reason, never vacuously complete. Its identity uses `SEAT/@missing-workspace/STEP`, distinct from the seat-scoped `SEAT/STEP`, and the handoff preserves that distinction. Thus a paired captain assigned two workspaces has two obligations even if the second is unavailable.

An empty role/phase plan has state `no_steps`, distinct from `complete`: it preserves existing behavior and does not assert evidence was collected. Otherwise the denominator contains all resolved obligations. A phase is complete only when every obligation satisfies its own evidence requirement; absent seats remain visible as not started. Aggregate status must expose counts and the individual blocked, incomplete and absent items, rather than hiding them in a room total.

Joining a seat opens or resumes its `start` phase for the current incarnation. An authenticated close opens or resumes `close` before the existing board count or close decision. Attempts are append-only and bound to `(room, seat, incarnation, phase, workspace, step_id, step_revision, attempt)`; null workspace is the seat-scope sentinel, never a wildcard. Attempts retain claimant, timestamp, outcome, provenance and evidence needed to audit the result. A retry creates a new attempt. Replacing the occupant creates a fresh incarnation and fresh obligations; previous attempts remain queryable and cannot satisfy the replacement's checks. Rejoining the same authenticated incarnation resumes its attempts. The close flow must not treat an absent seat as having completed its plan.

## 3. Evidence and truth

| Requirement | Satisfying outcome | Trust boundary |
|---|---|---|
| `self_report` | `reported` | Authenticated claimant records a claim; it is never relabeled verified. |
| `independent_reader` | `verified` | A registered reader performs a successful scoped observation independently of the claimant; record reader identity, scope, time and result. |
| `peer_review` | `verified` | A named, authenticated reviewer distinct from the claimant reviews the scoped evidence and records the decision and provenance. |

`blocked`, `waived`, `unreadable`, `stale`, and `partial` do not count as verified or satisfy an independent requirement. A waiver is an explicit exception with actor and reason, not completion. A successful scoped read that observes an empty set may verify emptiness; a failed, inaccessible or partial read cannot. A green CI run establishes only the observed run's state: it does not identify who fixed it. A reviewer or reader must have access to the actual source and scope; identities and timestamps are audit evidence, not proof that a human judgment is correct.

## 4. Reload and historical phases

Validate and resolve the complete candidate catalog before an atomic apply: any error leaves the prior catalog, plans and evidence untouched. Compare obligations by seat, incarnation, phase, workspace, step ID and revision. Preserve unchanged, still-valid evidence; new or changed obligations open without inheriting old results. Retain removed or superseded obligations and evidence as retired history, excluded from the current denominator. An open phase is recomputed against the new version; a closed phase remains pinned to its historical catalog and plan. A newly introduced closing check requires fresh evidence for that check, never an unrelated prior result. On successful apply, notify each impacted joined seat of the changed obligations and version through an existing qualified delivery route; retain the notice durably if immediate delivery is unavailable. A roster-only change likewise recomputes open plans without deleting history.

## 5. Gates, recovery and handoff

An incomplete `start` prevents readiness, not access to mail, recovery, reporting or the ability to supply evidence. A `no_steps` start introduces no new gate. A clean close requires all applicable closing obligations satisfied and the existing close checks; `no_steps` does not claim they were completed. Before a close can proceed with unresolved obligations, an authenticated actor must explicitly choose incomplete close and record a named handoff owner, reason, every unresolved item and its next action. A bound session is that actor. So is the terminal admiral when no opening chief keeps the room (`formation-scale` §3): its close opens the closing phase and records the handoff the same way, and every other check here still applies. Persist that handoff and an `incomplete` close outcome atomically with close; make it visible in `formation status` and retain it for the next shift. Waivers, unreadable sources, absent seats and partial evidence remain visible in the handoff and cannot silently become a clean close. Existing authority checks and grants remain in force for every action, including choosing an incomplete close.

## 6. External trials and verification

`captain-workspace-health` and `chief-epic-handoff` are external house configuration trials, not embedded Formation policy or required built-in readers. The former can trial a captain's per-assigned-workspace health observations, including a missing secondary workspace; the latter can trial a chief's close handoff and independent review. Their source systems and access are house-specific. The implementation must keep tests for catalog compatibility and atomic rejection, absent and paired seats, zero-step roles, replacement and retries, all trust outcomes, successful empty reads, reload and retired history, phase pinning, notices, readiness, controlled close and unchanged grants. Trial results should report inaccessible sources and observed limitations, not invent success.

## 7. Concerns & Honest Limitations

- The evidence and incomplete-close command surfaces are built. Each house must configure its own trusted readers or reviewers, which need their own design and tests.
- A declared workspace list can itself be wrong; the system can preserve the denominator it is given but cannot discover omitted assignments.
- Independent reads can become stale and reviewers can err. Freshness policy and external source availability limit what verification means.
- A named handoff owner may be unavailable; the incomplete close preserves the obligation but cannot guarantee acceptance or execution.
- Notices depend on a qualified receiving host and existing delivery; a roster entry alone grants no route.

## Task References

No public issue or pull request is cited.
