---
title: Formation — Admiral seat
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-31
status: Deprecated
feature: admiral-seat
doc_role: overview
summary: A terminal call with no agent session is the admiral, who is a member of every room without joining and has a mailbox where what waits on him lands.
stage: shipped
next: Maintain the terminal caller, admiral seat, mailbox and skill guidance together.
---

# Formation — Admiral seat

Replaced by the general in [platoon-command](../../0-formation/references/released-cli.md#7-how-a-shift-works).

The operator approved this design on 2026-11-27 ([Decided](2_design.md#decided)). The approved [build](2_design.md#build) is complete: the terminal caller, admiral seat, default room, request and grant commands, and skill guidance are shipped.

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

The admiral is the one participant Formation has no record of.

| Observed | Cause |
| --- | --- |
| A command typed in a terminal is refused with `seat required` unless it passes `--as`, and it must pass `--room` as well. To read a room the operator names a seat that is not his | Formation knows two callers: a session that joined a seat, and a seat named with `--as`. A person at a terminal is neither |
| A request passed to the admiral is held for "the admiral", and his answer is recorded by a seat on his behalf or behind a flag ([delegated authority](../../delegated-authority/2_design.md#requests)) | He is a person in every design and a seat in none |
| 2026-11-27: a liaison seat was added mid-shift to carry decisions to the operator | Nothing of his own could receive them |

## Goal

- From a terminal the operator runs any Formation command with no `--as`, and with no `--room` while one formation is active.
- He is a member of every room without joining one.
- What waits on him lands in one mailbox, which he reads and answers from the terminal.
- No session becomes the admiral by naming him.

Out of scope: proving that a caller is the person (below), an inbox outside the terminal, notice on another device, and more than one admiral.

## Task References
