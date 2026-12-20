---
title: Formation — Platoon command
owner: codex
created_date: 2026-12-19
updated_date: 2026-12-20
status: Draft
feature: platoon-command
doc_role: overview
stage: designing
next: "Review group identity, platoon handoffs and the CLI migration before implementation."
type: design
summary: A repository starts with a lieutenant who directs hands-on work or supervises automation, and a colonel adjusts the chain of command as load changes.
tags: [platoon-command]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [0-formation, formation-scale, roster, seat-card, delegated-authority, watch, shift-messaging]
related_artifacts: []
---

# Formation — Platoon command

An operator can start a shift by naming repositories, who should do the work in
each and which providers to use. The opening chat becomes the colonel. It keeps
one route to the human general for decisions throughout the shift, even as
squads come and go or a captain takes over several platoons.

## 1. Motivation

The [scale study](../formation-scale/1_overview.md#1-motivation) recorded a
chief relaying individual reports and repeating decisions across repositories.
Dividing the shift among peer chiefs gives the operator several people to
coordinate. Fixed lineups also ask the operator to predict staffing before the
team has seen the work.

Give each repository one accountable lieutenant for the whole shift. A quiet
repository running a task drain may need only that seat. A busy one may have
several features under development at once. Add a captain when coordinating
those repositories consumes the colonel's attention.

## 2. Core Concepts

- A **group** is one searchable session across repositories. It contains a
  single battalion for now.
- A **unit** groups work at a particular scope. A **rank** describes a duty.
  A **seat** identifies a participant on the group's roster.
- A **platoon** covers one repository and uses one provider family. Its
  **mode** selects the primary executor. In attack, squads implement changes.
  In defend, automation processes the backlog and the lieutenant handles exceptions.
- A **company** gives several platoons one captain who can settle shared
  issues. A **squad** gives one feature or worktree to a sergeant and up to
  two temporary helpers.
- One [Formation database](2_design.md#one-store-per-formation-home) holds
  all groups in a home. The operator edits [duty.toml](2_design.md#duties-from-a-file).
  Seats are database records. Each group keeps [durable evidence](2_design.md#durable-verification-artifacts)
  in one artifact directory with the originating seat recorded on each item.

## 3. At a Glance

An illustrative order assigns attack to Orbit and Formation, defend to Scribe
and Canon, Codex to Orbit and Scribe, Claude to the others, and asks for an
architecture advisor. The result has eight agent seats before any private
joins. The general is the human operator.

```text
g-23  Army group · General
└── Battalion · Colonel
    ├── Major · Architecture (advisory)
    ├── Orbit · Codex · attack · Lieutenant
    │   └── Squad 1 · Sergeant
    ├── Formation · Claude · attack · Lieutenant
    │   └── Squad 1 · Sergeant
    ├── Scribe · Codex · defend · Lieutenant
    └── Canon · Claude · defend · Lieutenant
```

| Concern | Where to read | Public reference |
| --- | --- | --- |
| The first order and subsequent staffing | [Operating model](2_design.md#1-from-an-order-to-a-group) | Pending |
| Changing execution or reporting lines | [Handoffs](2_design.md#3-changing-who-does-the-work) | Pending |
| Closing a shift and briefing the next one | [Seats and handoff](2_design.md#seats-and-handoff) | Pending |
| Commands, compatibility and checks | [CLI](2_design.md#5-command-surface) | Pending |
| How to decide when to delegate | [Decisions](4_decisions.md) | Pending |

The proposed hierarchy would replace the lineup rules in the
[project design](../0-formation/2_design.md) and the peer chiefs in
[Scale](../formation-scale/2_design.md) for new groups. Existing shifts keep
their original contracts. This review covers design only.

## Task References

- Pending public reference for the initial design review.
