---
title: Formation — Shift messaging
owner: codex
created_date: 2026-11-24
updated_date: 2026-12-30
status: Draft
feature: shift-messaging
doc_role: overview
summary: Durable seat mail between Claude, Codex and Antigravity roster seats, delivered by host hooks and fed by one shared watch reader.
stage: building
next: Refresh and trust Codex hooks, then measure delivery on the next shift.
---

# Formation — Shift messaging

Today a mailbox belongs to a seat in a group that lasts one shift. In the unbuilt [standing-groups design](../standing-groups/2_design.md), the group would persist, but a seat with the same name in a later shift would have a separate mailbox.

The operator approved this shape on 2026-11-25 ([Decided](2_design.md#decided)). A formation on 2026-11-26 showed that the Codex hold delayed typed input. The operator approved the queue wake after trial 5 on the receiving desktop build. The same day he approved [a longer Claude hold](2_design.md#a-claude-seat-after-its-hold) and four trials of it.

Sections that record observations, decisions, trials and builds keep the names of their time. The [names table](../0-formation/1_overview.md#names-in-older-records) gives today's names.

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

The operator talks mainly to a chief and an aide, and at times to the captain of a workspace. Claude sessions reach each other through the app's session messages, and a Codex parent reaches its children through the collaboration tools. Nothing crosses the two.

The formation of 2026-11-25 ran one Codex captain among Claude sessions on one Mac, and showed three costs:

1. **Chief to Codex captain.** The chief wrote a comment that began `FOR <seat>` on the captain's task record, and the captain found it when it next read the record. Two sessions on one machine talked through a tracker on another, and the record filled with routing notes.
2. **Codex captain to chief.** Nothing woke the chief. It read the captain's record at a fallback check twice an hour, so an answer could wait 40 minutes.
3. **The sentry polls in a model.** Each read is a turn even when nothing changed, which is why a pace script rations them ([Formation design](../_archived/0-formation/2_design.md#ranks)).

On 2026-11-25 the operator proposed a mailbox for each unit that needs one. A subagent could watch the mailbox alongside CI and pull requests, and the sender could use its unit name from the active Scribe group. The operator suggested using hooks because a Codex child cannot wake its parent.

## Goal

A Claude colonel and a Codex lieutenant on one machine exchange an ask and its answer without the operator carrying it, without a task record carrying it, and without either session polling in a model. A CI failure reaches a lieutenant the same way. Antigravity conversations can also be staffed as roster seats and receive mail through their hooks.

Out of scope: more than one machine, enforcing who may message whom, and providers other than Claude, Codex and Antigravity. Antigravity is a supported roster host; idle wake and blocking-request desktop notifications remain unavailable until qualified on the receiving host ([Antigravity](2_design.md#antigravity)).

## Task References
