---
title: Formation — Commitments
owner: claude
created_date: 2026-12-16
updated_date: 2026-12-19
last_validated: 2026-12-16
status: Deprecated
feature: commitments
doc_role: overview
stage: designing
next: The operator reviews the design and decides the three open points in §4.
type: design
summary: A chief records what it promised the admiral, who carries it, when to look next and what proves it done; the room wakes the chief when the look falls due or evidence arrives.
tags: [commitments]
paths: ["crates/formation-core/src/app/watch/**", "crates/formation-core/src/app/hook.rs", "crates/formation-core/src/app/request/**"]
related_features: [watch, shift-messaging, delegated-authority, seat-procedures, roster]
related_artifacts: []
---

# Formation — Commitments

Won't build: Formation is in maintenance mode (admiral, 2026-12-19).

A **commitment** is a promise a chief made to the admiral, kept in the room: what he asked, who holds it, when to look next and what proves it done. When the next look falls due, or evidence arrives first, the room wakes the chief. The promise stays listed until the chief closes it with what was seen, and it moves to the next shift with its history.

This is a proposal. The operator approved the capability and asked for the design. Nothing here is built.

[Design](2_design.md) · [Decisions](4_decisions.md)

## 1. Motivation

A chief accepts work in chat and hands it on. Whether anyone looks again depends on the chief remembering, or on a line in its shift record and a wake about every two hours ([role: chief](../../../../plugin/skills/formation/references/role-chief.md#duties)). Nothing lists what was promised, and nothing notices a promise that nobody looked at.

| Observed | What was missing |
| --- | --- |
| The order to design this feature was accepted on 2026-12-13. Its mail was stored by 05:16Z and acknowledged at 07:54Z. The next shift passed without starting it, and the design began on 2026-12-17 (UTC) | Nothing showed the order as late, and nothing raised it in the next shift |
| On 2026-11-26 three envelopes to a Claude seat waited about an hour after its hold ended ([shift messaging](../../shift-messaging/2_design.md#a-claude-seat-after-its-hold)) | `stored` was visible only to a seat that thought to look |
| Some asks have no task: a question to pass on, a date to find out, a thing to check tomorrow | A tracker holds work, so these live only in the chat |

Not measured: how many asks a chief holds at once, and how many have been lost.

## 2. Core Concepts

| Term | Meaning |
| --- | --- |
| Commitment | One accepted ask, kept until it is closed or carried to another room |
| Holder | The chief that answers for it. Always a seat with the role `chief` |
| Delegate | The seat doing the work, when there is one |
| Next check | When the holder must look again. Every open commitment has one |
| Check | The period from that moment, or from new evidence, until the holder records what it found |
| Evidence | Something that says the state may have changed: an item from a watch, or the delegate's report. It prompts a look and proves nothing by itself |
| Review | The holder's record of what it found, with the next check |
| Late | A check that has been open for 15 minutes with no review |

### How it differs from what exists

| Record | Answers | Ends when |
| --- | --- | --- |
| [Request](../../delegated-authority/2_design.md#requests) | Who decides this question? | Someone with the authority settles it |
| [Mail](../../shift-messaging/2_design.md#mailbox) | What did one seat tell another? | The seat has read it |
| [Watch](../../watch/2_design.md#the-watch-set) | What changed in a source outside the room? | A seat removes it |
| [Seat procedure](../../seat-procedures/2_design.md) | Did this seat do its starting and closing duties? | The shift closes |
| A tracker's task | What work is to be done, and is it done? | The tracker says so |
| **Commitment** | What did we promise the admiral, and has anyone checked? | The holder closes it with what was seen |

A commitment points at requests, tasks and pull requests. It copies none of their state.

## 3. At a Glance

| Concern | Designed in |
| --- | --- |
| The record and its fields | [2_design.md §1](2_design.md#1-the-record) |
| Commands and the list | [2_design.md §2](2_design.md#2-commands) |
| When the chief is woken, and when it is not | [2_design.md §3](2_design.md#3-checks-and-wakes) |
| Evidence that brings a check forward | [2_design.md §4](2_design.md#4-evidence) |
| Recovery from a failed wake, a dead reader or a restart | [2_design.md §5](2_design.md#5-recovery) |
| Another chief, another shift | [2_design.md §6](2_design.md#6-transfer) |
| What a commitment never does | [2_design.md §7](2_design.md#7-authority) |
| Two worked examples | [2_design.md §9](2_design.md#9-two-examples) |
| Stages and proof | [2_design.md §11](2_design.md#11-build) |

## 4. Open points for the operator

Each has one recommendation, and the design is written as if it holds.

| # | Point | Options | Recommended |
| --- | --- | --- | --- |
| 1 | Who may hold a commitment | a. Chiefs only; a captain asked directly passes the ask to its chief. b. Captains too, for their own workspace | a. One list then holds every promise. Widening it later changes one rule |
| 2 | Closing as done on the delegate's word | a. Allowed, and marked `reported` everywhere it is shown. b. Refused: the holder must have seen the result itself | a. Some results a chief cannot open. A refusal would teach it to claim a look it never took |
| 3 | Closing a room that has open commitments | a. The close succeeds and names how many to carry. b. It is refused until each is closed or handed off | a. Most promises are meant to outlive the shift, so b would stop nearly every close |

## Task References

No public issue or pull request is cited.
