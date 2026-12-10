---
title: Formation — Scaling chiefs, advisors and model-agnostic roles overview
owner: advisor
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: formation-scale
doc_role: overview
stage: designing
next: Review and approve the scaling design before updating code, skill files and the house file.
type: design
summary: Unbounded advisors with blind parallel design rounds, multi-chief captain segmentation across groups, and model-agnostic roles where model tables are suggestions only.
tags: [formation-scale]
paths: ["crates/formation-core/src/app/**", "plugin/skills/formation/**"]
related_features: [0-formation, roster, delegated-authority, rule-catalog, role-reference, watch]
related_artifacts: []
---

# Formation — Scaling chiefs, advisors and model-agnostic roles overview

Formation today assumes one chief (`0-chief`), at most one advisor (`0-advisor`) and fixed model-to-role bindings in `units.yaml`, provider references and the operator's house file. This design removes all three ceilings: a shift may run any number of advisors (including blind two-advisor design rounds), any number of chiefs segmenting captains into subject groups (starting flat, with an optional upper chief when operator reading load demands it), and any capable model in any role.

## 1. Motivation

On 2026-12-10 the operator lifted the per-role ceilings on advisors and chiefs and removed fixed model-to-role rules, citing two real pressures:

- **Parallel independent designs across models.** The operator added extra advisor seats on different hosts so a design task can be routed independently to two advisors for blind selection. Hardcoding one `0-advisor` seat and binding design work to one model blocks that workflow.
- **Single-chief fan-out limits.** Evidence from a live single-chief shift running five captains, two sergeants and three advisors showed that five captains was workable only at noticeable relay cost: every captain-to-captain fact passed through the chief (one cross-repo ruling generated five outbound messages plus three follow-ups), one captain's decision request crossed an already-made ruling waiting in its inbox, the chief mistyped a task ID that a captain repeated back, skipped a standards check on a four-repo copy, compacted context once mid-shift, and turned most chief turns into one-by-one event relays to the operator. The chief estimated the practical ceiling of one chief nearer eight captains than fifty. Scaling to dozens of captains requires segmenting captains into groups under separate chiefs.

## 2. Core Concepts

- **Advisor pool and blind round.** Any number of advisor seats (`0-advisor`, `0-advisor-2`, … or group-scoped `<grp>-0-advisor`), each reporting only to its chief with no peer edges; on request, a chief routes one design brief to two or more advisors under strict isolation rules so the operator selects blind.
- **Command group and group chief.** A cluster of related workspaces whose captains share one `reports_to` chief (`<grp>-0-chief` when reporting to the admiral, or `<grp>-1-chief` when reporting to an upper `0-chief`). Each group chief's rank authority covers its own command span — the workspaces of the captains reporting to it — rather than the whole room.
- **Flat peer chiefs vs. upper chief.** Two to four groups start flat (peer chiefs talk directly to the admiral, avoiding an extra relay tier). When the number of groups exceeds what the operator wants to read directly, an optional top-level `0-chief` sits above `<grp>-1-chief` seats using the request-routing hierarchy already present in `app/request/rule.rs`.
- **Model-agnostic roles.** A role defines duty, reporting line and default authority class, never a required model or effort. Model tables in the skill and provider docs become non-binding examples; the roster records the actual model and effort each seat runs.

## 3. At a Glance

| Concern | Planned owner | Reference |
| --- | --- | --- |
| Unbounded advisors and blind design rounds | `plugin/skills/formation/references/role-advisor.md`, `role-chief.md`, `units.md`, `assets/units.yaml` | [2_design.md §2](2_design.md#2-multiple-advisors-and-blind-design-rounds) |
| Multi-chief groups, span-scoped grants, top-level admiral mail and `request carry` | [crates/formation-core/src/app/](../../../crates/formation-core/src/app/) | [2_design.md §3–§4](2_design.md#3-multiple-chiefs-and-captain-groups) |
| Model-agnostic roles and full audit of model rules | `plugin/skills/formation/` and operator's house file (operator's own diff) | [2_design.md §5](2_design.md#5-model-agnostic-roles) |
| Observed need versus untried mechanisms | Evidence from single-chief 5-captain shift | [2_design.md §1, §7](2_design.md#1-observed-need-and-what-is-untried) |

## Task References

No public issue or pull request is cited.
