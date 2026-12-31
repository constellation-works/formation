---
title: Formation — Roster view
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-31
status: Deprecated
feature: roster
doc_role: overview
summary: Two read commands list the formations in the home and show one formation's seats beside their live state, and a recorded close tells an ended formation from a running one.
stage: shipped
next: Maintain the roster commands and skill guidance together.
---

# Formation — Roster view

Replaced by `group list`, `group show` and the seat commands in [platoon-command](../../0-formation/references/released-cli.md#5-command-surface).

The operator approved this design on 2026-11-27 ([Decided](2_design.md#decided)).

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

Nobody can ask Formation who is in a formation, or which formations exist.

| Observed | Cause |
| --- | --- |
| 2026-11-27: the day's roster was written six times, as comments on the chief's record: at the start, then for each seat or unit that was added | The roster is prose on a record. `formation roster check` validates a draft and stores nothing, so no command prints the line-up |
| The same day one seat joined the room without being on any roster, and a staffed sergeant never joined. Neither was visible from one place | `formation mail who` lists the seats that joined, with no rank, workspace or parent. The comment lists the seats that were planned. Nothing compares the two |
| The home directory held three rooms, one of them closed that morning. Nothing on disk told it from the running one | Close-out stops the watches and closes the notes group. The room itself records no end |

The [delegated-authority design](../../delegated-authority/2_design.md#the-roster-in-the-group) already puts each seat's rank, workspace and parent in the room with `roster apply`. The roster view adds the way to read it.

## Goal

- One command lists every formation in the home and says whether each is still open.
- One command shows a formation: each seat with its rank, workspace, model, record and parent, beside whether it is joined and reachable now.
- The planned seats and the joined seats are compared in that view.
- A formation's end is recorded in its room.

Out of scope: editing a roster from the view, a history of roster changes, a room that lives outside the home, and a pane or page. `--json` is what a pane would read later.

## Task References
