---
title: Formation — Standing groups
owner: codex
created_date: 2026-12-30
updated_date: 2026-12-31
status: Draft
feature: standing-groups
doc_role: overview
stage: designing
next: Complete the remaining confirmation trial cases (app terminal panel, SSH, long lists, Linux, screen-control session) before authorizing implementation.
type: design
summary: What a team keeps across shifts, what ends at close and why a unit needs explicit grants.
tags: [standing-groups]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [0-formation, delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation — Standing groups

> This design is unbuilt. An [initial macOS trial](2_design.md#macos-trial-december-2026) passed for the window and password check; app terminal panel, SSH, long lists, Linux and a session with screen control remain untried. [Current behavior](../0-formation/2_design.md#today)

[Project](../0-formation/1_overview.md) · [Design](2_design.md) · [Decisions](4_decisions.md)

## 1. Motivation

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

A documentation team wants the same review instructions every morning.
Its editor may prepare changes every day, but publication might be allowed
only for one afternoon. A handoff should survive a change in the team's
repositories without passing yesterday's permission to a new occupant.

## 2. Core concepts

A **group** defines the team across shifts. A **shift** holds one working
copy of that definition, its seats and what they do. A **unit** describes
a position and a **seat** carries the assignment. **Duties** say what to do,
**rules** guide conduct and **grants** specify what someone may decide.

## 3. At a glance

| Lifetime | Records |
| --- | --- |
| Machine | Shared defaults, registered paths and confirmations |
| Group | Workspaces, units, duties, rules, classes and proposed standing grants |
| Shift | Resolved copy, assignments, mail, requests, watches, day grants, reports and handoff |

[Opening a shift](2_design.md#5-a-shift) connects it to the group's last
closed shift. The new lead can follow up a question still with the operator.
The editor can read the previous handoff for their repository, even when
another repository has left the group.

## 4. Accepted decisions

1. [Confirm the complete list](4_decisions.md#a-standing-grant-needs-the-operators-presence)
   once in a Formation window with an operating system password or fingerprint
   check. An [initial macOS trial](2_design.md#macos-trial-december-2026) passed
   for the window and password check; remaining cases and Linux stay open before
   implementation.
2. [Require explicit grants](4_decisions.md#no-unit-carries-a-right)
   for shipped and custom units alike.
3. [Keep deployment facts on the commander's seat](4_decisions.md#a-seat-carries-its-unit).
   Bare `unit list` continues to show definitions. `roster list` shows assignments.

## Task References

- No public reference yet.
