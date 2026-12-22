---
title: Formation — Seat protocol
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-08
status: Deprecated
feature: seat-protocol
doc_role: overview
stage: designing
next: The operator reads the design and decides the six open points in §4.
type: design
summary: Formation owns who answers what (escalate, relay, consult, classes and routes) for a seat filled by a session or a resident alike; a tracker loads that as one document and keeps the decision record, the hold and the floor.
tags: [seat-protocol]
paths: ["crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**"]
related_features: [delegated-authority, rule-catalog, seat-home, roster]
related_artifacts: []
---

# Formation — Seat protocol

Won't build: Formation is in maintenance mode (admiral, 2026-12-19).

The **seat protocol** is the set of rules for who answers a question: which seat may settle it, which seat must read it first, and where it goes when neither can. Formation owns the protocol. A tracker that enforces it, Orbit today, keeps the **mechanism**: the decision record, the hold on a call, and the floor it enforces in code. The tracker loads the protocol as one document and defines none of its own.

This is a proposal. The operator adopted the split between protocol and mechanism on 2026-12-08 and asked for this design. Nothing here is built, and nothing here is approved.

[Design](2_design.md) · [Decisions](4_decisions.md)

## 1. Motivation

The rules for who answers what are kept twice, in two vocabularies, and each copy covers one way of filling a seat.

| Observed | Cause |
| --- | --- |
| A captain that is a session holds classes (`ship`, `land`). A captain that is a resident holds rights (`dispatch`, `promote`, `merge`). The two lists name the same authority and share no word | Formation's authority classes and Orbit's mandate rights were designed apart ([delegated authority](../../delegated-authority/2_design.md#classes); Orbit's `docs/design/resident-orchestrator/specs/mandate-and-authority.md`) |
| A resident's listed call is read by a second seat before it runs. A session captain's is read by nobody. A session's request goes up through the chief; a resident's goes straight to the operator's queue and never meets the chief | Peer checks exist only in Orbit, for residents of one owner host (`docs/design/resident-consensus/`). Passing a request up exists only in Formation, for sessions |
| Orbit holds two tables of who answers: lists for a seat's own calls and decisions, and an approved routing of every request by kind (`docs/design/human-decision-channel/specs/decision-routing.md`). Formation holds a third: class, default holder and grants | Each was added where its first user was |
| Formation's role files tell a session captain that a request on an Orbit consensus gate is never its to answer, with or without a grant | The two records cannot see each other, so the only safe rule was to keep them apart |

The operator's direction is that the check between seats belongs with the seats: the layers above a workspace will need it too, and residents will have to join the same structure before seats on many hosts can check each other.

Not measured for this design: how often the two vocabularies caused a wrong act or a wasted ask. The sample behind Orbit's routing design counted 200 decision requests in one workspace; no count exists for Formation's requests over the same days.

## 2. Core Concepts

Terms follow the constellation's glossary of the delegation model. Two are new here and are proposed as glossary edits ([2_design.md §12](2_design.md#12-glossary-edits-proposed)).

| Term | Meaning |
| --- | --- |
| Seat | A slot for one role, filled by a session or by a resident. The protocol addresses the seat and never what fills it |
| Escalate | Up one layer: a question the asking seat cannot settle |
| Relay | Down: the admiral's words, carried with their source |
| Consult | Sideways: a check by a peer before a settlement stands |
| Class | A kind of authority a seat may hold. The only word for authority, in Formation and in a tracker |
| Undo cost (new) | What it takes to take an answer back: nothing, rework, or it cannot be taken back |
| Route (new) | What must happen before an answer stands: `alone`, `reader`, `quorum` or `admiral` |
| Floor | The classes only the admiral holds, whatever any record says, and the tracker's own acts under them |
| Protocol document | Formation's export of classes, standing holders and routes. The one thing a tracker loads |
| Mechanism | What the tracker keeps: the decision record, the hold, the lease, the wake, the caller check, the log |

## 3. At a Glance

| Concern | Designed in |
| --- | --- |
| The three directions and their rules | [2_design.md §1](2_design.md#1-three-directions) |
| One vocabulary for authority, and the table from Orbit's rights | [2_design.md §2](2_design.md#2-one-vocabulary-for-authority) |
| Which seat answers which decision | [2_design.md §3](2_design.md#3-which-seat-answers) |
| The route record and the protocol document | [2_design.md §4 and §5](2_design.md#4-the-route) |
| What moves out of Orbit, and what Orbit keeps | [2_design.md §6](2_design.md#6-what-moves-and-what-stays) |
| A session and a resident under one protocol | [2_design.md §7](2_design.md#7-a-session-or-a-resident-alike) |
| Earlier decisions this changes | [2_design.md §8](2_design.md#8-recorded-decisions-this-changes) |
| The four renames | [2_design.md §9](2_design.md#9-the-renames) |
| Stages, the first with no code | [2_design.md §10](2_design.md#10-build) |

## 4. Open points for the operator

Each has one recommendation. The design is written as if each recommendation holds.

| # | Point | Options | Recommended |
| --- | --- | --- | --- |
| 1 | How a tracker gets the protocol | a. It loads a document the operator applies, and reads its own stored copy afterwards. b. It asks Formation on each call. c. Formation writes the tracker's configuration file | a |
| 2 | The key of a route | a. Class and undo cost; Orbit's kinds become classes and nothing stored changes. b. Orbit's kinds, kept as their own table of lists beside classes. c. Class only | a |
| 3 | Rights finer than a class (`dispatch`, `promote` and `promote_held` all fall under `ship`) | a. Collapse them; narrow with a route on the operation. b. Keep rights as named parts of a class. c. Add a class for each right | a |
| 4 | A day grant, or a grant relayed by a seat | a. It binds Formation's records only and never reaches a tracker. b. It reaches the tracker at once. c. It reaches the tracker after the admiral confirms it there | a |
| 5 | `handoff` → `submission` in Orbit | a. Prose and the glossary only; identifiers, stored names and commands keep `handoff`. b. Also commands, tools and the dashboard, with aliases. c. Everything | a |
| 6 | Orbit's approved routing stages that add kinds and readers | a. Build them on classes, after the protocol document exists. b. Build them as approved, and rename later | a |

## Task References

No public issue or pull request is cited.
