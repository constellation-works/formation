---
title: Formation — Platoon command
owner: codex
created_date: 2026-12-19
updated_date: 2026-12-31
status: Accepted
feature: 0-formation
type: reference
summary: How Formation runs a shift, from one order to a handoff, with a colonel, a lieutenant for each repository and optional captains, and the map of every other design.
tags: [0-formation]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation — Platoon command

> This reference describes the released CLI until the switch to [standing groups](../../standing-groups/1_overview.md).

An operator can start a shift by naming repositories, who should do the work in
each and which providers to use. The opening chat becomes the colonel. It keeps
one route to the human general for decisions throughout the shift, even as
squads come and go or a captain takes over several platoons.

This is the design for Formation as a whole. The operator
approved it in [#782](https://github.com/constellation-works/formation/pull/782).
Version 2 of the command line is built from it, and real shifts now run on it.

[Design](released-cli.md) · [Vision](../3_vision.md) · [Decisions](../4_decisions.md)

## The other designs

Each mechanism has its own folder. This table lists each one once. Stage and next
step are on the [feature board](../../FEATURES.md).

| Area | Design | What it settles |
| --- | --- | --- |
| Who may decide | [delegated-authority](../../delegated-authority/1_overview.md) | Classes, day grants and requests, and what no seat may settle |
| | [rule-catalog](../../rule-catalog/1_overview.md) | The operator's standing directions as rules beside grants |
| How seats talk | [shift-messaging](../../shift-messaging/1_overview.md) | Seat mail between providers, delivered by host hooks |
| | [watch](../../watch/1_overview.md) | The watches a group keeps, and the one reader that runs them |
| | [mail-log](../../mail-log/1_overview.md) | Reading a group's mail, threads and one status screen |
| How it is shown and installed | [terminal-output](../../terminal-output/1_overview.md) | One table writer for every read command |
| | [setup](../../setup/1_overview.md) | `formation init` and `formation update` |

Archived, with the reason at the top of each:

- Replaced by version 2: [0-formation](../../_archived/0-formation/1_overview.md),
  [admiral-seat](../../_archived/admiral-seat/1_overview.md),
  [formation-scale](../../_archived/formation-scale/1_overview.md),
  [role-reference](../../_archived/role-reference/1_overview.md),
  [roster](../../_archived/roster/1_overview.md),
  [seat-card](../../_archived/seat-card/1_overview.md) and
  [seat-folder](../../_archived/seat-folder/1_overview.md).
- Never built, or removed: [commitments](../../_archived/commitments/1_overview.md),
  [seat-home](../../_archived/seat-home/1_overview.md),
  [seat-procedures](../../_archived/seat-procedures/1_overview.md),
  [seat-protocol](../../_archived/seat-protocol/1_overview.md) and
  [shift-roi](../../_archived/shift-roi/1_overview.md).

### Names in older records

Decisions, trials and closed groups keep the words of their time.

| Older word | Now |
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

A captain now coordinates several platoons, which no older rank did.

## 1. Motivation

Running several AI sessions by hand has three costs:

- **The operator becomes the router.** Sessions that cannot reach each other ask
  the operator, who carries messages and answers questions another seat could settle.
- **Sessions pile up.** Nobody knows which are live, what each may do or which one
  owns a problem. Two of them fix the same thing.
- **Context is lost at the edges.** A long session compacts and forgets. A new day
  starts from whatever the last message said.

More sessions do not fix this alone. Each carries its own context, and each message
costs tokens at both ends. A shift earns its place only if it lowers what reaches
the operator for each piece of work shipped.

The first line-ups solved part of it. The
[scale study](../../_archived/formation-scale/1_overview.md#1-motivation) then recorded
one lead session relaying single reports and repeating decisions across repositories.
Splitting the shift between several leads gave the operator more people to coordinate.
Fixed line-ups also asked the operator to predict staffing before anyone had seen
the work.

So each repository gets one accountable lieutenant for the whole shift. A quiet
repository whose tasks a drain is working may need only that seat. A busy one may
have several features under way at once. A captain joins when coordinating those
repositories takes up the colonel's attention.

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
- One [Formation database](released-cli.md#one-store-per-formation-home) holds
  all groups in a home. The operator edits [duty.toml](released-cli.md#duties-from-a-file).
  Seats are database records. Each group keeps [durable evidence](released-cli.md#durable-verification-artifacts)
  in one artifact directory with the originating seat recorded on each item.

## 3. At a Glance

An illustrative order assigns attack to Library and Garden, defend to Handbook
and Catalog, Codex to Library and Handbook, Claude to the others, and asks for an
architecture advisor. The result has eight agent seats before any private
joins. The general is the human operator.

```text
g-7  Army group · General
└── Battalion · Colonel
    ├── Major · Architecture (advisory)
    ├── Library · Codex · attack · Lieutenant
    │   └── Squad 1 · Sergeant
    ├── Garden · Claude · attack · Lieutenant
    │   └── Squad 1 · Sergeant
    ├── Handbook · Codex · defend · Lieutenant
    └── Catalog · Claude · defend · Lieutenant
```

| Concern | Where to read |
| --- | --- |
| The first order and subsequent staffing | [Operating model](released-cli.md#1-from-an-order-to-a-group) |
| Changing execution or reporting lines | [Handoffs](released-cli.md#3-changing-who-does-the-work) |
| Closing a shift and briefing the next one | [Seats and handoff](released-cli.md#seats-and-handoff) |
| Commands, compatibility and checks | [CLI](released-cli.md#5-command-surface) |
| How a shift runs from day to day | [How a shift works](released-cli.md#7-how-a-shift-works) |
| What is removed, kept or replaced from before | [Retirement list](retirement.md) |
| How to decide when to delegate | [Decisions](../4_decisions.md) |

This hierarchy replaced the line-ups of the first design and the peer leads of the
scale design. Closed groups keep their original records.

## Task References

- [#781](https://github.com/constellation-works/formation/pull/781) added the first version of this design.
- [#782](https://github.com/constellation-works/formation/pull/782) added the home database, `duty.toml` and durable evidence, as approved.
- [#898](https://github.com/constellation-works/formation/pull/898) made watches work in version 2 groups.
