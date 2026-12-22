---
title: Formation — Commitments decisions
owner: claude
created_date: 2026-12-16
updated_date: 2026-12-19
last_validated: 2026-12-16
status: Deprecated
feature: commitments
doc_role: decisions
type: design
summary: Commitments live in the room and are carried, the schedule is the record itself, delivery is not pickup, and a check or evidence neither closes nor permits anything.
tags: [commitments]
paths: ["crates/formation-core/src/app/watch/**", "crates/formation-core/src/app/hook.rs", "crates/formation-core/src/app/request/**"]
related_features: [watch, shift-messaging, delegated-authority, seat-procedures, roster]
related_artifacts: []
---

# Formation — Commitments decisions

[Overview](1_overview.md) · [Design](2_design.md)

These are proposed with the design and stand once the operator approves it.

## A commitment lives in its room and is carried

**Recorded:** 2026-12 · proposed with the design
**Principles:** CP-3 over CP-4: following requests costs a carry step at each shift change.

### Context

A commitment outlives the shift it was made in, and a room belongs to one shift. A single store in the Formation home, outside every room, would need no carry at all.

### Decision

Keep commitments in the room's store and copy the open ones forward with `carry`, as requests are. A record that a seat must be woken about belongs in the same database as that seat's mail.

### Consequences

- Finding a check due and storing its mail is one transaction. With a store in the home, every wake would span two databases. With this choice, only the carry does.
- The authority check in each room covers commitments with no new rule, and one room's promises are not readable from another.
- Cost: a shift that forgets to carry leaves its promises behind. The notice on `roster apply` and `list --all-rooms` make that visible and do not prevent it.

## The record is the schedule

**Recorded:** 2026-12 · proposed with the design
**Principles:** CP-1, CP-7

### Context

A wake at a time is usually a scheduled job. A job can outlive the thing it was for, can be lost in a restart, and needs its own cancelling and moving.

### Decision

Store the time on the commitment and compute what is due from open records. No feature in Formation keeps a separate timer for something the store already knows.

### Consequences

- Closing, passing or rescheduling needs no cancellation, and a restart loses nothing.
- Cost: something must be looking. With no reader and no hook running, a due check waits until one of them does.

## Delivery is not pickup

**Recorded:** 2026-12 · proposed with the design
**Principles:** CP-1 over CP-4: a delivered check that nobody answers costs up to two more turns.

### Context

A hook can show that text entered a session's turn. It cannot show that the session acted. Ordinary mail stops at `delivered`, and an order can sit there unnoticed.

### Decision

Show `stored`, `delivered` and `acknowledged` as different states, and let only an act by the holder end a check. Anything built on delivery that needs an action follows the same rule.

### Consequences

- A check lost to a compaction or a replaced session comes back.
- Cost: a chief that did the work and recorded nothing is asked again.

## Time and evidence prompt, and never decide

**Recorded:** 2026-12 · proposed with the design
**Principles:** CP-1 over CP-4: a person or a chief has to look even when a probe already shows the answer.

### Context

A probe that sees a merge could close the commitment, and a due check could be read as leave to act. Both save a turn.

### Decision

A check, a watch item and a delegate's report each open a look and do nothing else. Closing is an act by the holder that says whether the holder saw the result or was told of it. No timer, item or report is ever an approval or a grant.

### Consequences

- A merged change that is not live stays open, and every act after a wake meets the same authority check as before it.
- Cost: the plainest results still take a chief's turn to close.

## Task References

No public issue or pull request is cited.
