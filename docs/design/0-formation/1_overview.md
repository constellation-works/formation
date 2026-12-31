---
id: DS-00
title: Formation
owner: codex
created_date: 2026-12-19
updated_date: 2026-12-31
status: Draft
feature: 0-formation
doc_role: overview
stage: designing
next: Review the shift lifecycle and its authority boundaries before implementation.
type: design
summary: How a standing group organizes shifts, who decides, and where to find each design.
tags: [0-formation]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [standing-groups, delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation

> Standing groups are designed but unbuilt. [Current behavior](2_design.md#today) · [Usage](../../usage.md)

Formation coordinates people and agent sessions working across repositories.
A team can finish a shift, change its staffing and return to the same work.
The next lead needs the handoff and unanswered questions. A new seat needs
its own instructions and an explicit answer about what it can decide.

[Design](2_design.md) · [Vision](3_vision.md) · [Decisions](4_decisions.md) · [Feature board](../FEATURES.md)

## 1. Motivation

The [original motivation](references/released-overview.md#1-motivation)
also explains how duplicate work, repeated questions and lost context
led to one accountable owner per repository.

Across three shifts, five recurring problems traced back to how Formation
defined a group. These observations describe the earlier shifts.

| Observation | Cause |
| --- | --- |
| At least 31 of 163 grants in the longest shift repeated a standing instruction | A grant ended with its group and the house file could only restrict authority |
| 18 of 52 seats had no unit, including advisers and reviewers | The fixed unit catalog lacked positions for their work |
| Two workers were entered as lieutenants and gained default shipping and landing rights their briefs withheld | The rank supplied rights even when chosen only to fit a worker onto the roster |
| Seats could not read the preceding handoff after a team opened with four of its previous five repositories | Matching required exactly the same repository set |
| Two projects received the same duties | One machine file supplied duties by rank |

### Illustration

Suppose a team maintains a library and a handbook. On Monday both need work.
On Tuesday only the handbook needs attention. Matching shifts by their exact
set of repositories would lose Monday's handoff. Reusing Monday's roster
would give Tuesday's staff assignments that have already ended.

Formation keeps the team definition stable and records each period of work
separately. Success means Tuesday's team can find Monday's pending decision,
explain its own permissions and leave Monday's private mail alone.

## 2. Core concepts

| Term | What it answers |
| --- | --- |
| Group | Which workspaces, units, duties, rules and standing grants belong together across shifts? |
| Shift | Which copy of the definition applies to this period of work? |
| Unit | What kind of position is this, who can report to it and how does it relate to workspaces? |
| Seat | Who holds this assignment in this shift, with which unit, scope and superior? |
| Duty | What must the seat do at the start, during work or at close? |
| Rule | What instruction applies throughout the work? |
| Grant | Which decision may the seat settle, in which workspace and under what limit? |

## 3. At a glance

```text
Garden group        library and handbook
  First shift       lead
                      library owner
                      handbook owner
                          editor
  Second shift      lead
                      handbook owner
```

The editor can prepare a correction under a duty. Publishing it requires a
grant. If nobody can decide, the lead takes the question to the operator.
If it remains with the operator at close, the next lead can follow it up.

## The other designs

| Design | Where to look |
| --- | --- |
| [Standing groups](../standing-groups/1_overview.md) | Registered files, custom units, confirmations, shift changes and migration |
| [Delegated authority](../delegated-authority/1_overview.md) | Decision classes, requests, limits and the route to the operator |
| [Rule catalog](../rule-catalog/1_overview.md) | Directions for seats and where each instruction came from |
| [Shift messaging](../shift-messaging/1_overview.md) | Delivery across providers and what a host can wake |
| [Watch](../watch/1_overview.md) | Probes, notices and responsibility for reading them |
| [Mail log](../mail-log/1_overview.md) | Threads, receipts and status |
| [Terminal output](../terminal-output/1_overview.md) | How people read command results |
| [Setup](../setup/1_overview.md) | Installation, client integration and updates |

The archived designs explain why each was retired.

- Replaced by version 2: [0-formation](../_archived/0-formation/1_overview.md),
  [admiral-seat](../_archived/admiral-seat/1_overview.md),
  [formation-scale](../_archived/formation-scale/1_overview.md),
  [role-reference](../_archived/role-reference/1_overview.md),
  [roster](../_archived/roster/1_overview.md),
  [seat-card](../_archived/seat-card/1_overview.md) and
  [seat-folder](../_archived/seat-folder/1_overview.md).
- Never built, or removed: [commitments](../_archived/commitments/1_overview.md),
  [seat-home](../_archived/seat-home/1_overview.md),
  [seat-procedures](../_archived/seat-procedures/1_overview.md),
  [seat-protocol](../_archived/seat-protocol/1_overview.md) and
  [shift-roi](../_archived/shift-roi/1_overview.md).

### Names in older records

Decisions, trials and closed groups keep the words of their time.

| Older word | Equivalent in the released CLI |
| --- | --- |
| Admiral | General |
| Chief, manager, lead | Colonel |
| Captain or orchestrator of one workspace | Lieutenant |
| Lieutenant or sergeant in a workspace's unit | Sergeant |
| Advisor | Major |
| Aide, sentry, specialist | No seat. Watches replace the sentry, and a major can hold a subject |
| Room | Group |
| Seat card | The brief on a roster entry |
| Solo, duo, trio, squad | A platoon in attack or defend mode |

## Task References

- #781 introduced the project design.
- #782 recorded the shared store, duties and evidence.
