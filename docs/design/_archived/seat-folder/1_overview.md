---
title: Formation — Seat folder
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-31
status: Deprecated
feature: seat-folder
doc_role: overview
summary: Each seat gets a folder inside its room for the files it keeps between turns, created and reported by `mail join`.
stage: building
next: Verify the briefs and run reference use the seat folder for every scratch reference.
---

# Formation — Seat folder

Version 2 seats have no folder. See [platoon-command](../../0-formation/references/released-cli.md#one-store-per-formation-home).

The operator chose the room directory on 2026-11-27 ([Decided](2_design.md#decided)). The draft proposed creating and reporting the folder from `mail join`. The implementation and its corrections are recorded in the design.

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

A seat keeps a few files between turns: the probe scripts its watches run, the asks it is holding for one batched message, its mute list and a log. The briefs call the place `{scratch}` and say nothing about where it is. In practice the captain filled it with a folder under the checkout's scratch directory, `tmp/<group>/<seat>/`.

That directory is declared scratch: the umbrella ignores it and anyone may clear it. These files are not scratch. A watch stores the command line of its probe, and the reader runs that script every interval for as long as the room has a reader.

| Observed | Cause |
| --- | --- |
| 2026-11-27: the operator cleared the scratch directory during a shift. A sergeant's six watches lost their probe scripts, and its held and mute files were gone. It rebuilt them from its own transcript | Live seat state was stored where scratch is stored |
| 2026-11-21: a captain's context was cleared. Its wake loop and the script it ran were gone with the old session scratchpad, and the captain re-created them from its handoff | The same, with the session scratchpad as the place |

Formation already keeps a directory per room, `<home>/rooms/<room>/`, holding the inbox and the watch set. The probes that the watch set names lived outside it.

## Goal

- A seat's files are in a place that clearing scratch, cleaning a checkout or refreshing the session does not touch.
- Every seat finds that place the same way, whichever provider it runs on and however the room was selected.
- The files live exactly as long as the room's mail and watches do.

Out of scope: a schema for what a seat stores, a command to list or clean seat folders, more than one machine, and moving any of this into the room's database. The files stay plain files the seat writes with its own tools.

## Task References
