---
title: Formation — Seat protocol decisions
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-08
status: Deprecated
feature: seat-protocol
doc_role: decisions
type: design
summary: Proposed standing rules for the seat protocol: a tracker loads the protocol and asks nothing at run time, the class is the only word for authority, only standing entries reach a tracker, a route addresses a seat and never what fills it, and a move of ownership changes no outcome.
tags: [seat-protocol]
paths: ["crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**"]
related_features: [delegated-authority, rule-catalog, seat-home]
related_artifacts: []
---

# Formation — Seat protocol decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The five entries below are proposed with the [design](2_design.md). None is approved. Each is a standing rule: it settles cases the design has not seen.

## A tracker loads the protocol and asks nothing at run time

**Recorded:** 2026-12 · the seat-protocol design proposal
**Principles:** CP-1 over CP-4: a tracker's enforcement never waits on a second store that could disagree, at the cost of two operator acts per change

### Context

The protocol is Formation's and the enforcement is a tracker's. The tracker has to learn the protocol somehow. Two of Orbit's designs had already rejected an outside tool that decides each call, because a resident's every write would then depend on a second process and a second store agreeing with the first.

### Decision

Formation exports the protocol as one document. The operator loads it into the tracker by the tracker's own command, and the tracker reads its own stored copy from then on. No check a tracker makes waits on Formation, reads Formation's store or reads a room. This holds for every later tracker and every later part of the protocol.

### Consequences

- A tracker keeps working when Formation is not installed, not running or mid-upgrade.
- A change to who answers what takes two acts of the operator's: the catalog diff and the load.
- Cost: the tracker's copy can be stale, and until the operator loads a change, seats in the tracker follow the old protocol. A digest shows the difference and nothing repairs it.

## The class is the only word for authority

**Recorded:** 2026-12 · the seat-protocol design proposal
**Principles:** CP-3 over CP-2: the lists already disagreed, so one name now beats finer rights that use would shape later

### Context

A captain filled by a session held classes and a captain filled by a resident held rights. The lists named the same authority in different words, and Orbit's decision kinds added a third list that mixed authority with the cost of undoing an answer.

### Decision

A kind of authority has one name, a Formation class. A tracker declares which class each of its operations needs and adds no word of its own for authority. A property of an answer that is not authority, such as what it costs to undo, is kept as its own field and never as a class.

### Consequences

- One list answers what any seat may do, in Formation and in the tracker.
- A new tracker operation needs a class before it can be reached, so a gap in the catalog is found when the operation is added.
- A list that lets a reader or a panel settle a kind of decision is authority, so it is replaced by a grant of the class and a route. A route by itself never lets a seat settle anything.
- Cost: classes are coarser than the rights they replace. Three rights fall under `ship`, and a seat can no longer hold one without the others. The finer split is made with a route, which holds a call for the admiral where a missing right refused it outright.

## Only standing entries reach a tracker

**Recorded:** 2026-12 · the seat-protocol design proposal
**Principles:** CP-1 over CP-3: a seat's recorded grant would widen what a tracker enforces, so the two fills of one seat differ until the catalog changes

### Context

Formation lets a seat record a grant the admiral gave in its chat, effective at once and marked as entered by the seat that gains. That suits a record nothing enforces. A tracker enforces, and Orbit's rule is that only the person widens what a resident may do.

### Decision

A tracker's enforcement is fed only by the house catalog: the file the operator approves as a diff and loads himself. Nothing a seat can enter, a day grant, a day rule, a request or a relayed word, is an input to the protocol document. A widening relayed to a seat in a tracker stays a request only the admiral answers there.

### Consequences

- No seat can widen what a tracker lets it do, by any Formation command.
- The same rule already governs permission files ([seat home](../seat-home/4_decisions.md#no-session-writes-a-permission-file)), so both kinds of enforced record have one source.
- Cost: a grant the admiral gives a captain rank at midday changes what session captains may settle and changes nothing for a resident captain until the catalog changes. For that stretch the two fills of one seat differ.

## A route addresses a seat, never what fills it

**Recorded:** 2026-12 · the seat-protocol design proposal
**Principles:** CP-6 over CP-1: a session's shared rules stay on its instructions until a session can bind to a seat, and the gap is stated

### Context

Peer checks were built for residents and passing a request up was built for sessions. Each rule was written against the thing that filled the seat, so a seat's protocol changed when its filler did.

### Decision

Every rule of the protocol names a seat, a rank, a layer or a class. None names a session, a resident, a provider or a model. Where a rule cannot yet be enforced for one way of filling a seat, the rule is still the same and the gap is stated as a gap of enforcement.

### Consequences

- A workspace can change from a session captain to a resident captain without a second set of rules.
- A design that needs "if it is a resident" has found a missing mechanism, not a second protocol.
- Cost: until a session can be bound to a seat, the shared rules are kept by a session's instructions alone, and the design has to say so wherever it claims the two are alike.

## A move of ownership changes no outcome

**Recorded:** 2026-12 · the seat-protocol design proposal
**Principles:** CP-5 over CP-4: replaying recorded calls is the only evidence a move changed nothing, and separate stages cost extra carried text

### Context

Moving the tables from Orbit to Formation and making sessions and residents follow one protocol are two different changes. Done together, a wrong route after the move could not be told from an intended change of rule.

### Decision

A stage that moves where a rule is kept reproduces the outcomes of the stage before it, and is checked by replaying recorded calls. A change to an outcome, who reads, who settles, what reaches the admiral, is a separate stage with its own approval.

### Consequences

- The move can be verified mechanically: the same calls get the same routes.
- The operator approves each change of behaviour knowing it is one.
- Cost: the differences between a session and a resident outlive the move, some for several stages, and the documents must carry both behaviours until each is closed.

## Task References

No public issue or pull request is cited.
