---
title: Formation — Delegated authority
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-21
status: Accepted
feature: delegated-authority
doc_role: overview
summary: Authority becomes a record the general changes with one command, every ask above a lieutenant's row is a request that goes to the colonel first, and the general reads one list of what no seat may settle.
stage: building
next: Move the thirteen directions to the operator's grants file, link it and verify next shift.
---

# Formation — Delegated authority

The operator approved this design on 2026-11-27 ([Decided](2_design.md#decided)). Phases 0, 1, 2 and 4 are built: the authority and request commands, the public skill's request rule, and the notice rule in the colonel and provider references. Phase 3 is built in this repository: the grants file, `formation house load` and the start and close-out steps. What is left before `shipped` is the operator's part, writing the file and naming it in the house file.

The notice rule is written as not available on both Claude and Codex: no run has exercised a host notification from a colonel's session, so each provider reference sends the colonel to its next turn's list.

Sections that record observations, decisions, trials and builds keep the names of their time. The [names table](../platoon-command/1_overview.md#names-in-older-records) gives today's names.

[Design](2_design.md) · [Decisions](4_decisions.md)

Grants and requests cover interactive seats: the live Formation sessions that take asks and settle under a grant. A resident's authority is Orbit's, not this design's: its held calls and consensus gates are decided by Orbit (see its `docs/design/resident-consensus/`).

## Problem

Every decision above a captain's row reaches the admiral, and it reaches him in whichever chat the asking seat happens to be.

| Observed | Cause |
| --- | --- |
| 2026-11-27: the operator answered asks in the chief's chat, the advisor's chat and a captain's chat. One design was approved twice, once in each of two chats. A liaison seat was added mid-shift to carry decisions to him | A captain may ask the admiral directly whenever he is in its chat, and so may the advisor. No seat is the one place an ask waits |
| The same day the chief settled nothing above a captain's row. Two wording fixes to shared standards that changed no version, and a workspace's validation setting, each waited for the admiral | The chief holds no row. [Authority](../../../plugin/skills/formation/references/authority.md) says it advises and coordinates and does not approve, merge or ship |
| The operator's copy of the skill carries thirteen dated directions as paragraphs under its authority table: who may use a tracker override, who starts drains, one captain's completion flag, what a sergeant may rewrite | A grant is prose. No command reads it, the public plugin cannot carry it, and a seat learns its reach by reading the whole section |
| The chief keeps the list of what waits for the admiral by hand, as lines in comments on its own record, rewritten at each wake | An ask is free text in a mail body. Formation has no record of one |

## Goal

- An ask above a lieutenant's row waits in one place, with the colonel, and the general reads one list: what no seat may settle.
- The general widens or narrows what a rank or a seat may settle with one command, for a day or as a standing choice, and takes it back the same way.
- A decision made on the general's behalf names the grant it relied on, and the general can list every such decision and overturn one.
- Authority is Formation's own record. It reads nothing from a tracker and changes nothing a tracker or a host permits.

Out of scope: stopping a session from acting outside its row (Formation records who may decide; a host's permissions and a tracker's capabilities decide what a call can do), the unit line-ups, mail delivery, and what any rank settles by default today.

## Task References
