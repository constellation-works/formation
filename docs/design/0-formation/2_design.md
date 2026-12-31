---
title: Formation — Project design
owner: codex
created_date: 2026-12-19
updated_date: 2026-12-31
status: Draft
feature: 0-formation
doc_role: design
type: design
summary: How the group definition, shift records, assignments and authority fit together.
tags: [0-formation]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [standing-groups, delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation — Project design

> Standing groups are designed but unbuilt. [Current behavior](2_design.md#today) · [Usage](../../usage.md)

[Overview](1_overview.md) · [Decisions](4_decisions.md) · [Standing groups](../standing-groups/2_design.md)

## Today

The [released CLI design](references/released-cli.md) covers the current
commands, host limits, operator identity, [seat rules](references/released-cli.md#rules-every-seat-follows),
[handoff](references/released-cli.md#seats-and-handoff), close and
[failure modes](references/released-cli.md#failure-modes).
The [released overview](references/released-overview.md) includes the original staffing example.

In the released CLI a group is a working session. A colonel runs it,
a platoon covers one repository and ranks carry default rights. Deployed
units have separate records. The house catalog supplies rules and a machine
file supplies duties. Grants end with the group. The closest earlier handoff
depends on the repository set. The sections below describe the target model.

## 1. From an order to a group

A group gives successive shifts a stable identity. The operator registers
the definition once at a specific repository path. A workspace names a
repository the group works on. It may sit elsewhere. A checkout inside
another checkout cannot supply instructions by accident.

At opening, Formation combines the registered definition with machine and
shipped defaults. It validates the proposed roster and stores a resolved
copy with the shift. A seat can account for its instructions even after
another person edits the source file.

### One store per Formation home

| Where | What it holds |
| --- | --- |
| Repository | Reviewable group definition, including proposed standing grants |
| Machine | Shared definitions, registered paths and local confirmations |
| Shift in the store | Definition in force, roster and assignment history, requests, mail, watches, day grants, duty reports and handoff |
| Artifact directory | Evidence attributed to its originating seat and shift |

### Duties from a file

A duty describes a phase of work. A rule applies throughout. Each seat
can trace both to their source and see any explicit replacements.
[Text resolution](../standing-groups/2_design.md#2-which-text-applies)
defines how a group can tailor an instruction for one unit.

## 2. Units, seats and authority

A unit defines a position. A seat in a shift carries the assignment,
including the workspaces, provider, scope, completion condition and parent.
The commander's seat records what used to require a separate deployed unit.
Each workspace has at most one owner. Other seats may share the work.

The lead is the single contact for the operator. Reporting goes up to a
higher echelon. An adviser can report to a commander and cannot have
subordinates. These rules apply equally to shipped and custom positions.

A decision needs a grant that covers its class, workspace and limit.
A duty to review a change gives no right to publish it. The seat checks
its effective rights, then decides within the limit or sends a request up
the reporting line. The operator keeps reserved decisions.
[Grant evaluation](../standing-groups/2_design.md#4-grants) covers precedence,
confirmation and changes to a seat's own authority.

## 3. Changing who does the work

An assignment keeps its identity through a change of occupant. Its history
records who made the change and how claims, evidence and outstanding work
were handled. A successor verifies their binding before acting. A reused
seat name in another shift establishes no connection to the old occupant.

Changes to a running shift must preserve valid reporting and ownership.
A seat cannot use a move, reload or revoked restriction to increase its own
rights. A failed reload leaves the previous copy and its mail intact.
[Shift changes](../standing-groups/2_design.md#change-the-definition-during-a-shift)
specify what happens if a file edit succeeds but a concurrent change prevents
the reload.

## 4. When to add a captain

Several owners may need one coordinator for shared reviews or conflicting
work. A captain can handle that coordination while each owner keeps their
assignment. A small team can report directly to the lead. The same question
should reach the operator once whichever structure the team chooses.

## 5. Command surface

Group commands manage standing definitions. Shift commands manage one
period of work. A unit query describes positions and a roster query shows
assigned seats. The [proposed command map](../standing-groups/2_design.md#6-commands)
separates the two lifetimes and lists old forms that could be misread.

### Records and readers

Seat mail is private to its participants under the shift's access rules.
A stored receipt establishes that mail exists. Delivery, acknowledgement
and a decision are separate events. A watch reports an observation through
the same mail system. Even a successful delivery grants no right to act.

## 6. Migration and verification

The switch takes place between shifts. Older stores remain readable, with
their original unit records. An operator can associate a closed shift with
a registered group while preserving the source record. Ambiguous names
must fail before any write. See the [migration plan](../standing-groups/2_design.md#7-one-breaking-release)
and the [earlier retirement record](references/retirement.md).

## 7. How a shift works

1. The operator chooses a group and staffing. The lead opens a shift and
   checks changes since the previous one, including unconfirmed grants.
2. Each occupant verifies the seat, reads applicable instructions and sees
   the last handoff for the repositories it covers.
3. Seats work within their scope, report evidence and escalate decisions.
   Each owner keeps responsibility for its work even if automation runs it.
4. Owners hand off unfinished work. The lead summarizes the shift and closes
   it after checking the evidence. With no owners, the lead supplies the
   summary and confirms closure.
5. The next lead sees any question still waiting on the operator. An
   answered question stays closed. A request still held by a seat remains
   in the earlier shift and belongs in the handoff.

## 8. Concerns & Honest Limitations

- An [initial macOS trial](../standing-groups/2_design.md#macos-trial-december-2026)
  passed for the confirmation window and password check on 2026-12-31;
  the app terminal panel, SSH, long lists, Linux and a session with
  screen control remain untried. A machine that cannot verify the
  operator must rely on day grants.
- A host can deliver mail without waking a session. A seat must know
  which delivery route was verified on its own host.
- A person still judges whether an action fits a written limit. Formation
  cannot prevent a separate client from using credentials it already has.

## Task References

- #781 introduced platoon command.
- #782 documented the shared store and durable evidence.
- #898 added watches for version 2 groups.
