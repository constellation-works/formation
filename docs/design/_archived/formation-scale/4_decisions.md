---
title: Formation — Scale decisions
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-21
last_validated: 2026-12-10
status: Deprecated
feature: formation-scale
doc_role: decisions
type: design
summary: Proposed standing rules for a large shift. A division is a chief's subtree, chiefs are peers under the admiral, a chief settles only inside its reach, a role names a duty and never a model, and a round is independent by rule.
tags: [formation-scale]
paths: ["plugin/skills/formation/**", "crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**"]
related_features: [0-formation, roster, delegated-authority]
related_artifacts: []
---

# Formation — Scale decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The operator approved these entries with the [design](2_design.md) on 2026-12-10. Each is a standing rule: it settles cases the design has not seen.

## A division is a chief's subtree

**Recorded:** 2026-12 · the formation-scale design proposal
**Principles:** `CP-3` over `CP-4`: one role and one room serve every size of shift, at the price of a derived view for each division

### Context

A shift past one chief's span needs more chiefs. They could be a new rank, a room each, or the
role the roster already has, repeated.

### Decision

A division is a seat with role `chief` and everything that reports to it. It is not a rank, a
room or a field on a seat. Every chief reads the chief's role file. A mechanism added for a large shift must leave a shift with one chief exactly
as it is.

### Consequences

- Any future grouping of seats is expressed through `reports_to`, not a second structure.
- Cost: the roster stores no division name, so a view of one division is derived each time,
  and the chief's role file has to read correctly from two positions.

## Chiefs are peers under the admiral

**Recorded:** 2026-12 · the formation-scale design proposal
**Principles:** `CP-9` over `CP-4`: nothing stands between a chief and the owner of the decision, and the owner then talks to several chiefs

### Context

With several chiefs, either one chief sits above the others and brings the admiral everything,
or each chief talks to him. The first draft chose a chief above. The operator did not see how
one chief could carry every other chief's requests and its own, and chose to deal with several
chiefs. The shift's own evidence points the same way: what broke first with five captains was
every message between units going through one seat.

### Decision

No chief reports to another. Each commands one division, talks to the admiral directly and
passes its requests to him. His view of the whole shift is a command over the room's requests,
not a seat. Work that belongs to the room and not to a division, such as applying the roster
and closing the room, is a duty of the chief that opened the shift and gives it no authority
over the others.

### Consequences

- No seat can settle a decision that binds two divisions. It is the admiral's.
- A new room-wide duty goes to the opening chief as a duty. It is never a reason to add a rank.
- When the chiefs outgrow one operator, the next step is a front door that commands nobody,
  not a chief above chiefs.
- Cost: the admiral talks to as many chiefs as there are divisions, and everything that
  crosses two divisions and needs a decision reaches him.

## A chief settles only inside its reach

**Recorded:** 2026-12 · the formation-scale design proposal
**Code anchors:** `crates/formation-core/src/app/grant/rule.rs::reach`, `Reach::Division`, `effective_for_seat`, `evaluate_one`
**Principles:** `CP-1` over `CP-9`: authority follows what a seat commands, so some rulings climb that a chief could have judged

### Context

Before this rule, a grant to the rank `chief` covered the room. With two chiefs that would give
each of them the other's workspaces. The rule is built: `reach` derives a chief's reach from the
reporting chain, and `crates/formation-core/src/app/grant/tests/grant.rs` covers it. What
remains is skill text and house-file division names, not authority logic.

### Decision

In a room with several chiefs, a chief's rank grants and defaults reach the workspaces staffed
beneath it and no others. A room's only chief reaches the room. A decision that binds
workspaces outside a chief's reach is passed to the admiral, whatever grant that chief holds.

### Consequences

- The same rank grant means a different set of workspaces for each chief.
- Cost: every ruling across two divisions goes to the admiral, including ones a chief
  understood well enough to settle.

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
no hidden branch and no claim of blindness. The chief judges the drafts, and the design says
what a reader of the commits can still learn.

### Consequences

- A seat that reads another draft is not stopped; it is a breach to report, as any broken
  order is.
- Cost: the chief cannot prove a draft remained independent because every seat can
  read every worktree.

## The chief judges a round

**Recorded:** 2026-12 · operator request
**Principles:** `CP-1` and `CP-4`: retain fair final approval and model disclosure while reducing
the admiral's review burden

### Context

The admiral could read every full draft and choose among them, but comparing several side by
side asked too much of one person.

### Decision

The admiral orders a round; the chief reads every draft in full, chooses one and folds in the
best of the others. The chief opens one `design` request for the admiral to approve that
document or send it back, and names any writer who shares the chief's model.

### Consequences

- The admiral approves or returns one document.
- Cost: the chief may judge a draft from a writer using the same model, so the request names
  that overlap.

## Task References

No public issue or pull request is cited.
