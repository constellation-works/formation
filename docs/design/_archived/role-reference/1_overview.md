---
title: Formation — Role references
owner: claude
created_date: 2026-11-27
updated_date: 2026-12-31
status: Deprecated
feature: role-reference
doc_role: overview
summary: One Formation skill in which every role reads one reference of its own, a seat card replaces the per-role briefs, and each role's record carries the crew of the seat that holds it.
stage: building
next: Write the operator's house file, retire the second skill copy and verify records next shift.
---

# Formation — Role references

Replaced by `duty.toml`, `rank show` and one short skill file for each rank. See [platoon-command](../../0-formation/references/released-cli.md#duties-from-a-file).

The operator approved this design on 2026-11-27 ([Decided](2_design.md#decided)). Phase 1 (role files, seat card, record fields and skill check), this repository's part of phase 2 (the house-file step and not-yet-verified list) and phase 3 (record check) are built; the house file and retiring the second copy belong to the operator's repository.

[Design](2_design.md) · [Decisions](4_decisions.md)

## Problem

A seat learns its job from three places, and the skill that holds two of them exists twice.

| Place | What it holds | Size |
| --- | --- | --- |
| The brief, pasted as the seat's first message | The role's procedure with the day's values filled in | Captain 13,549 bytes, sergeant 13,474 |
| The skill, which the brief sends the seat back to by section or reference name | The rules, the authority table, records, refresh, close-out | 3,578 bytes of `SKILL.md` and 37,421 of references here |
| The operator's orchestration skills | How a captain claims and keeps its record | Outside this repository |

The operator's own coordination repository keeps a second copy of the skill, with its own briefs. That copy is the one a formation runs from today. Both copies load in every session under the name `formation`.

| Observed | Cause |
| --- | --- |
| The second copy's `SKILL.md` is 66,145 bytes and 916 lines, four times the 16,000-byte budget and nearly twice the 500-line one ([STD-11](../../../standards/STD-11-agent-context/STD-11.md) §R16). A captain's brief sends it to that file for its rules | One file holds every role's rules, the reasons and the dated history, and nothing checks its size |
| The sergeant brief is 18,119 bytes in one copy and 13,474 in the other. The advisor has a brief in one copy and no entry at all in this one | Every rule change is made twice, by hand ([STD-11](../../../standards/STD-11-agent-context/STD-11.md) §R2 allows one canonical directory) |
| 2026-11-27: all four records of the day (the chief's and three captains') showed a crew nobody chose. One captain ran on one model family and its record named another | The chief files each record with no crew, so the tracker draws one from a pool and redraws it when the complexity changes. [Start](../../../../plugin/skills/formation/references/start.md) step 3 names the tags and the complexity but no crew, and the captain brief's claim step names the plan only. The rule exists, in a skill neither step points at |
| The same day the advisor had no record. Its state was the design task it happened to be writing, so the seat had no row beside the chief's and the captains' | The unit definitions give the advisor's record as "the design task it writes for" |
| A record filed that day with its crew set kept it: the tracker logged the crew as explicit | Setting the crew at filing is enough to stop the draw |

The first three rows are one fault: no single file is the place where a role's instructions live. The record rows are what falls through when a rule has to be remembered across files.

## Goal

- A seat reads `SKILL.md` and one reference to know its whole job. The day's values reach it on one short card.
- A rule about a role is written once, in that role's file.
- There is one Formation skill. An operator's own choices live outside it, in a file the skill reads.
- Every role's record has a title, tags and a crew that are set when it is filed and are checked by a command.
- The skill's size and links are checked in CI.

Out of scope: changing what any rank may decide, the unit line-ups, mail, watches, or the orchestration skills. Changing how the tracker pilots a record task is also out of scope.

## Task References
