---
title: Formation — Shift ROI telemetry and baseline — Decisions
owner: codex
created_date: 2026-12-10
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Deprecated
feature: shift-roi
doc_role: decisions
type: design
summary: Formation measures distinct operator asks against verified shipments and reports incomplete observations and censored durations explicitly.
tags: [shift-roi, telemetry]
paths: ["crates/formation-core/src/app/**", "crates/formation/src/command/**", "plugin/skills/formation/references/close-out.md"]
related_features: [0-formation, roster, delegated-authority, mail-log, watch]
related_artifacts: []
---

# Formation — Shift ROI telemetry and baseline — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The four entries below are proposed with the [shift-roi design](2_design.md) as standing rules governing how Formation measures shift efficiency and compares against unattended baselines.

## Formation owns shift reporting while Orbit remains a read-only evidence source

**Recorded:** 2026-12 · the shift-roi design proposal
**Principles:** `CP-6`, `CP-7` over `CP-4`: captains read Orbit owner records at close-out rather than coupling Orbit execution and Formation shifts into one runtime protocol

### Context

Evaluating whether a staffed Formation shift outperforms a solo session plus Orbit residents requires evidence from both systems: Formation holds seats, grants, requests, mail and watches, while Orbit holds tasks, landed deliveries, operational attention and resident cycle checkpoints. One alternative was to merge Formation seats and Orbit residents into a single shared seat protocol inside Orbit so one store could emit the entire shift report directly.

### Decision

Formation owns staffed shift outcomes, close-out aggregation and the baseline comparison report. Orbit remains the standalone execution core and supplies task, delivery, decision, attention and resident cycle evidence strictly through read-only owner-workspace queries. No Formation telemetry feature may require Orbit residents to join Formation rooms or merge Formation authority classes into Orbit's execution guard.

### Consequences

- Orbit stays portable and self-contained for users who run drains and operational residents without Formation.
- Staffed shifts and solo-plus-residents baselines are compared side by side over the same owner workspace outcomes without distorting either system's authority model.
- Cost: close-out reconciliation must join records across Formation's room store and Orbit's workspace stores by explicit `(workspace_selector, record_id)` references rather than reading one monolithic database table.

## Operator exposure is counted once per decision episode across channels and carries

**Recorded:** 2026-12 · the shift-roi design proposal
**Principles:** `CP-1`, `CP-3` over `CP-4`: seats record explicit cross-channel links on relays so one operator question is never counted multiple times

### Context

A single question waiting on the operator routinely crosses multiple records: an Orbit `dr-*` decision or act request on the workspace owner, a Formation mail relay to `0-chief`, a Formation request carried from one room to the next via `request carry`, or a Scribe `open-item`. Counting raw records per store is trivial to implement, whereas deduplicating across channels requires canonical episode linking.

### Decision

Count a choice once at its first verified operator presentation, direct-ask receipt or attributable operator answer. A queue entry, seat relay or Scribe capture alone establishes only a candidate. Link each relay to an exact decision or episode. A task can contain several choices. A carry or same-fact retry preserves the episode. A material reopen after settlement needs its own exposure proof.

Apply the same receipt and evidence requirements to every operator-facing session and resident channel in both cohorts. An independent retrospective reviewer uses the authority in force at exposure to grade both cohorts.

### Consequences

- Relaying an existing Orbit decision up the chain of command or carrying an unanswered item across shift close-out does not penalize the shift a second time.
- Any future ask channel added to Formation or an external plugin joins the metric by mapping onto `exposure_key` rather than adding an unlinked counter.
- Cost: relays and direct chat asks must carry an explicit target record pointer (or `operator-ask` receipt during the pilot); unlinked prose relays force ask coverage to degrade to `partial` or `insufficient_evidence`.

## Coordination records and no-diff completions are excluded from the shipped-task denominator

**Recorded:** 2026-12 · the shift-roi design proposal
**Principles:** `CP-1`, `CP-5` over `CP-4`: every denominator candidate is checked for a landed integration-branch diff instead of reading raw `done` task counts

### Context

Every Formation shift opens chief, captain and advisor assignment tasks, and supervises audits or duplicate triage tasks that close as `done` without changing repository code. Using raw `done` task counts from the tracker as the denominator of `asks_per_shipped_task` would let a larger lineup lower its apparent ratio simply by creating and closing its own coordination tasks.

### Decision

Join each landed diff to its owner delivery or documented manual task-to-merge link. A PR count alone cannot establish this join. The denominator `verified_shipped_tasks` admits only unique `(owner_workspace_selector, task_id)` records with a verified non-empty commit landed on the workspace's integration branch within the window. Coordination assignments, audits and `no-diff-expected` completions are reported in a separate `no_diff_completions` counter and never enter a productivity or ROI denominator.

### Consequences

- Adding seats to a formation never inflates the denominator that judges whether those seats earned their keep.
- Manual merges and drain deliveries are judged by the same integration-branch landing criterion, credited once to the owner workspace task ID.
- Cost: genuine investigative or operational repair work that produces no repository commit earns zero denominator credit and must be read from the secondary `attention_clearance` and `no_diff_completions` fields.

## Missing, degraded or wide-interval observations report insufficiency, never zero

**Recorded:** 2026-12 · the shift-roi design proposal
**Principles:** `CP-1`, `CP-5`

### Context

Three telemetry inputs in a multi-provider shift are structurally incomplete: live `orbit.attention` delta reads have no resolved-event feed and can return empty lists when `degraded` is non-empty; watches or resident cycles can have wide polling gaps ($\Delta > 300\text{s}$); and desktop sessions can join a Scribe group without recording provider token usage or turn logs. Defaulting absent counters to `0` or using the next healthy poll timestamp as an exact clearance time produces clean tables that misstate reality.

### Decision

Use exact opening and resolution events for the exact median. A poll inference requires two consecutive complete, untruncated reads with identical coverage omitting the subject. A delta or degraded read cannot establish absence. Report narrow midpoint estimates separately and retain bounds and censoring counts for all other cases. Missing session logs reduce coverage. Incomplete exposure or shipment evidence makes the comparison `insufficient_evidence`.

### Consequences

- A measured `0` in any close-out report carries proof that the underlying source was live, readable and complete over the window.
- Tooling gaps (such as uncataloged provider transcripts or paused watches) surface immediately in coverage ratios instead of hiding inside optimistic aggregates.
- Cost: early shifts with partial transcript capture or wide polling intervals will yield `partial` secondary totals or `insufficient_evidence` verdicts until capture coverage is closed.

## Task References

PR #537 defines the shift measures, fixture and matched comparison.
