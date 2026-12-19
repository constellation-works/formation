---
title: Formation — Shift ROI telemetry and baseline
owner: codex
created_date: 2026-12-10
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Deprecated
feature: shift-roi
doc_role: overview
stage: designing
next: Confirm two-reader agreement on the fixture and historical replay, then complete the Stage 1 entry record before field collection.
type: design
summary: Measure whether a staffed Formation shift lowers operator questions per verified shipped task against a matched seven-day solo-plus-residents baseline, using read-only Orbit and Scribe evidence without merging seat and resident protocols.
tags: [shift-roi, telemetry]
paths: ["crates/formation-core/src/app/**", "crates/formation/src/command/**", "plugin/skills/formation/references/close-out.md"]
related_features: [0-formation, roster, delegated-authority, mail-log, watch]
related_artifacts: []
---

# Formation — Shift ROI telemetry and baseline

Won't build: Formation is in maintenance mode (admiral, 2026-12-19).

A Formation shift earns its standing overhead only when it lowers the operator attention required per verified piece of work shipped, compared with running a solo session plus unattended Orbit residents ([Formation overview](../../0-formation/1_overview.md#how-we-know-it-works)). Today close-out asks the chief to record six shift measures by hand, leaves numerators, denominators and deduplication rules under-specified, and collects no matched baseline. This design defines an auditable close-out metric contract, a read-only evidence manifest across Formation, Orbit and Scribe, a deterministic fixture replay, and a matched two-window seven-day pilot — keeping Formation as the owner of shift outcomes and Orbit as the separate execution core.

## 1. Motivation

Formation now staffs multi-provider shifts across rooms, seat mail, watches and delegated authority grants, while Orbit runs drains and operational residents on workspace owner hosts. Without a rigorous close-out measurement contract, four failure modes distort any claim that a staffed lineup helped:

- **Cross-channel double counting.** One operator question frequently appears as an Orbit decision or act request, a relayed Formation mail notice, a Formation request carried across rooms, and a Scribe open item. Counting raw records instead of distinct decision episodes inflates or scrambles operator exposure.
- **Denominator self-inflation.** Larger formations open more orchestration, advisor and audit tasks that complete with no repository diff. Counting every `done` task in the tracker lets a heavy lineup improve its own ratio by filing coordination paperwork.
- **Silent missingness treated as zero.** Live Orbit attention deltas report new or changed items without a resolved-event stream, degraded probes return empty slices, and some provider sessions register in a Scribe group without transcript token capture. Treating absent records as zero clearance latency, zero usage or zero empty wakes manufactures false efficiency.
- **Unmatched comparisons.** Comparing a high-intake feature-design afternoon against a quiet overnight maintenance window confounds staffing efficiency with task-stakes mix and drain settings.

The operator commissioned this design to turn close-out metrics into a falsifiable engineering test before adding higher coordination layers. Nothing here is built or approved for runtime implementation yet.

## 2. Core Concepts

- **Shift ROI report.** The Formation-owned close-out record on the chief's assignment (with per-workspace and per-division slices) reporting the headline ratio, raw counts, secondary coordination metrics and evidence coverage for a bounded UTC window `[window_start, window_end)`.
- **Evidence manifest.** The structured list of read-only inputs backing a report: owner workspace selectors, room ID, UTC bounds, source cursors or digests, and explicit coverage flags (`complete`, `partial`, `missing`, `degraded`).
- **Decision exposure episode (`exposure_key`).** One question with evidence of presentation to the operator or a verified operator answer, deduplicated across Formation requests, room carries, same-fact reopens, Orbit decisions or act requests, Scribe open items and direct chat asks.
- **Verified shipped task.** A unique `(owner_workspace_selector, task_id)` whose change landed a verified commit on the workspace's integration branch within the window. Coordination assignments and `no-diff-expected` completions are reported separately and excluded from the denominator.
- **Attention episode (`episode_key`).** One continuous stretch during which a concrete problem `(owner_workspace_selector, item_kind, subject_id)` required attention, held stable across severity or fingerprint mutations and cleared by a source event or two consecutive complete same-scope omissions.
- **Matched baseline cohort.** Two predeclared seven-day windows over the same owner workspaces — one staffed Formation cohort and one solo-plus-residents cohort — matched on active hours, intake, backlog, stakes, drain policy, resident coverage and material incidents.

## 3. At a Glance

| Concern | Where it is settled |
|---------|---------------------|
| Boundary between Formation reporting and Orbit execution evidence | [2_design.md §1](2_design.md#1-ownership-and-collection-architecture), [4_decisions.md](4_decisions.md#formation-owns-shift-reporting-while-orbit-remains-a-read-only-evidence-source) |
| Authoritative sources, formulas, deduplication and missing/zero rules for all six close-out metrics | [2_design.md §2](2_design.md#2-close-out-metric-contract) |
| Matched seven-day comparison against solo plus residents and verdict states | [2_design.md §3](2_design.md#3-matched-seven-day-baseline-comparison) |
| End-to-end fixture replay covering carries, cross-channel relays, degraded probes, verified delivery and missing usage | [2_design.md §4](2_design.md#4-fixture-replay) |
| Pilot stages, collection owners, retention and early-stop insufficiency criteria | [2_design.md §5](2_design.md#5-bounded-pilot-plan) |
| Approved pilot choices and measurement limits | [2_design.md §6](2_design.md#6-approved-choices-and-limits) |
| Four standing governance rules for telemetry and denominators | [4_decisions.md](4_decisions.md) |

## Task References

PR #537 defines the shift measures, fixture and matched comparison.
