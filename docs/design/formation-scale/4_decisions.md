---
title: Formation — Scale decisions
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: formation-scale
doc_role: decisions
type: design
summary: Proposed standing rules for a large shift. A division is a chief's subtree, one seat brings things to the admiral, a chief settles only inside its reach, a role names a duty and never a model, and a round is independent by rule.
tags: [formation-scale]
paths: ["plugin/skills/formation/**", "crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**", "crates/formation-core/src/app/mail/**"]
related_features: [0-formation, roster, delegated-authority]
related_artifacts: []
---

# Formation — Scale decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

These entries are proposed with the design and bind nothing until the operator accepts it.

## A division is a chief's subtree

**Recorded:** 2026-12 · the formation-scale design proposal
**Principles:** `CP-3` over `CP-4`: one role and one room serve every size of shift, at the price of a longer path to the admiral

### Context

A shift past one chief's span needs more chiefs. They could be a new rank, a room each, or the
role the roster already has, repeated.

### Decision

A division is a seat with role `chief` and everything that reports to it. It is not a rank, a
room or a field on a seat. A division chief reads the chief's role file, and one chief has no
chief above it. A mechanism added for a large shift must leave a shift with one chief exactly
as it is.

### Consequences

- Any future grouping of seats is expressed through `reports_to`, not a second structure.
- Cost: the roster stores no division name, so a view of one division is derived each time,
  and the chief's role file has to read correctly from two positions.

## One seat brings things to the admiral

**Recorded:** 2026-12 · the formation-scale design proposal
**Code anchors:** `crates/formation-core/src/app/mail/send.rs::only_the_chief`
**Principles:** `CP-9` over `CP-4`: the owner gets only his decisions, in one queue, and an urgent one takes a step longer to arrive

### Context

With several chiefs, each could mail the admiral. He read one relay per event from a single
chief already.

### Decision

Whatever the number of chiefs, only the chief with no chief above it mails the admiral's seat
and presents his queue. Every other seat reaches him through a request. He may still type in
any chat.

### Consequences

- A division chief's send to the admiral is refused like any other seat's.
- Cost: a blocking request from a captain waits for two chiefs' turns before he sees it.

## A chief settles only inside its reach

**Recorded:** 2026-12 · the formation-scale design proposal
**Code anchors:** `crates/formation-core/src/app/grant/rule.rs::scope_workspace`
**Principles:** `CP-1` over `CP-9`: authority follows what a seat commands, so some rulings climb that a chief could have judged

### Context

A grant to the rank `chief` covers the room today. With two chiefs that gives each of them the
other's workspaces.

### Decision

A chief's rank grants and defaults reach the workspaces staffed beneath it and no others. The
chief with no chief above it reaches the room. A decision that binds workspaces outside a
chief's reach is passed up, whatever grant that chief holds.

### Consequences

- The same rank grant means a different set of workspaces for each chief.
- Cost: every ruling across two divisions goes to the shift chief or the admiral, including
  ones a division chief understood well enough to settle.

## A role names a duty, never a model

**Recorded:** 2026-12 · the formation-scale design proposal
**Principles:** `CP-7` over `CP-8`: the generic part is the duty and the model is a choice at the edge, so earlier corrections that were written as model rules stop being enforced

### Context

The skill, its unit definitions and the project design each fix a model per rank, and a few
rules infer a rank from a model. The operator directed that no role is bound to a model.

### Decision

No skill text, unit definition, command or check refuses, renames or re-ranks a seat because
of its model. A table of models per role is an example. A seat's model comes from the order,
then the house's line-up, then the example, and the roster records what the seat runs.

### Consequences

- An order that departs from a unit's line-up names roles; a list of models no longer selects
  them.
- Cost: nothing stops an expensive model in a cheap duty, or a weak one in a seat that filters
  for a stronger one. Those were rules, and they become advice.

## A round is independent by rule

**Recorded:** 2026-12 · the formation-scale design proposal
**Principles:** `CP-5` over `CP-1`: the design states what it cannot guarantee in place of a lock that would not hold

### Context

A round is worth its cost only if the drafts are written apart. Every seat runs as one user on
one disk, and a commit names its writer's model family.

### Decision

A round's independence is a rule in the role files and nothing more. Formation adds no lock,
no hidden branch and no claim of blindness. The chief presents drafts by letter, and the
design says what a reader of the commits can still learn.

### Consequences

- A seat that reads another draft is not stopped; it is a breach to report, as any broken
  order is.
- Cost: the admiral cannot treat a pick between two models as blind.

## Task References

No public issue or pull request is cited.
