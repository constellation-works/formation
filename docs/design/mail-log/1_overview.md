---
title: Formation — Mail log and status
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-31
status: Accepted
feature: mail-log
doc_role: overview
summary: The general reads every envelope in a group with one command, replies link into threads, and one status screen shows the group, his inbox and the latest mail.
stage: building
next: Verify the group status figures against mail, roster, request and watch commands.
---

# Formation — Mail log and status

Today the mail log covers one group’s working session. In the unbuilt [standing-groups design](../standing-groups/2_design.md), the log would stay with the shift even when the group starts another one.

The operator approved this design on 2026-11-27 ([Decided](2_design.md#decided)). It builds on the rule that a call from the operator's own terminal is the general's ([how a shift works](../0-formation/references/released-cli.md#7-how-a-shift-works)). The [read-only status command](../../usage.md#room-status) is available.

Sections that record observations, decisions, trials and builds keep the names of their time. The [names table](../0-formation/1_overview.md#names-in-older-records) gives today's names.

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

The operator cannot read what his seats said to each other without opening each chat.

| Observed | Cause |
| --- | --- |
| 2026-11-27: one room held more than 120 envelopes, and no command listed them | `mail inbox` shows the caller's unacknowledged mail and `mail sent` the caller's own sends. Nothing reads the room |
| Seats cite earlier mail in prose, by receipt number or by a made-up id | An envelope has a sender, a recipient, an id, a body and delivery times. It has no field for the mail it answers |
| Seeing a shift at a glance takes a command per subject: seats, watches, and soon the roster and the requests | Each record has its own read command and nothing puts them on one screen |

## Goal

- One command lists a group's mail, newest first, for the general.
- A reply is linked to what it answers, so a matter can be followed from its first message to its last.
- One command prints the state of the current formation on one screen: the group, the seats, the general's inbox, the open requests and the latest mail.
- Every view has a JSON form, so a pane or a window built later reads the same commands.

Out of scope: a graphical view or a tmux layout (below), searching message text, and editing or deleting mail.

## Task References
