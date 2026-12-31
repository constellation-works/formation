---
title: Formation — Watch set
owner: claude
created_date: 2026-11-26
updated_date: 2026-12-30
status: Accepted
feature: watch
doc_role: overview
summary: A watch set kept in the group that seats change while it runs, one reader with standbys, and a command that lists what is being watched.
stage: building
next: Verify each lieutenant's watch set and count stopped-reader notices on a formation day.
---

# Formation — Watch set

Today the group owns the watch set. In the unbuilt [standing-groups design](../standing-groups/2_design.md), each shift would have its own set. Watches would not carry over automatically.

The operator approved this shape on 2026-11-26 ([Decided](2_design.md#decided)). The group stores the watch set and runs it with a leased reader and standbys.

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

`formation watch` already runs any command as a probe and mails a seat what is new ([shift messaging](../shift-messaging/2_design.md#watch), [usage](../../usage.md#watching)). The plugin ships two probes: Orbit attention for a workspace, and red CI on a repository's base branch and open pull requests. A seat can write a script and watch it today.

On 2026-11-26 (UTC) the operator asked for a dynamic watch set. A seat should be able to add its own script and watch for changes in Orbit attention, red CI on pull requests in selected repositories, and other conditions.

The probes he asks for exist, and he could not tell. The formation of that day showed why:

| Observed on 2026-11-26 | Cause |
| --- | --- |
| The operator took `watch` for a mailbox reader | No command shows what a room watches. The room stores what was sent and never which watches exist |
| One watch process was running for three captains, started by a captain for itself | The plugin tells only a sentry to start one, and no sentry had joined the room. Nobody could see the gap |
| The one running watch was started with `--timeout 3600` | When it ends, nothing restarts it and no seat is told |

Reading the code adds four limits. No incident has shown them yet.

1. **The probes are fixed at launch.** They are arguments of the process, so adding or dropping one means stopping and restarting it.
2. **One interval and one recipient** serve every probe of a process.
3. **A fingerprint is remembered for the life of the room.** Orbit hashes an attention item's condition state into its fingerprint. A condition that clears and returns in the same state is never sent again.
4. **A trial run consumes what it finds.** Running a new probe once without `--to` hands its items over, so the real watch stays silent about them.

## Goal

- A seat adds, changes or drops a watch with one command while every other watch keeps running.
- One command shows what the group watches, when each watch was last read, and whether anything is reading.
- A reader that stops is noticed by the seats that depend on it within one of their turns.

Out of scope: more than one machine, rules on who may add a watch (a group admits cooperating seats under one OS account), a model inside the watch, and new probes. A new thing to watch stays a new script.

## Task References
