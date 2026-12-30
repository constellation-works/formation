---
title: Formation — Rule catalog
owner: claude
created_date: 2026-12-07
updated_date: 2026-12-30
last_validated: 2026-12-07
status: Accepted
feature: rule-catalog
doc_role: overview
stage: shipped
next: —
type: design
summary: The general's standing directions on how seats act become typed rules beside the grants, in one house catalog, with a scope, a subject, a source and visible supersession.
tags: [rule-catalog]
paths: ["crates/formation-core/src/app/grant/**"]
related_features: [delegated-authority, role-reference]
related_artifacts: []
---

# Formation — Rule catalog

Today a group loads its rules from a house catalog. The unbuilt [standing-groups design](../standing-groups/2_design.md) would draw rules from machine and group files, so a project could keep its rules across shifts.

A grant records who may decide. A **rule** records how a seat acts: a standing direction of the general's, with the seats and workspaces it binds, the subject it is about, where he gave it and what it replaces. Rules live beside standing restrictions in the house catalog, and a seat lists the rules that bind it with one command.

The operator asked for this design and approved it on 2026-12-07. Stage 1 is shipped: the version 2 catalog, its load and check, and the rule lists. The catalog ends at stage 1: stage 2 (day rules and the overlap check) and stage 3 are won't-build (the operator, 2026-12-19).

Sections that record observations, decisions, trials and builds keep the names of their time. The [names table](../0-formation/1_overview.md#names-in-older-records) gives today's names.

[Design](2_design.md) · [Decisions](4_decisions.md) · [House file migration](references/house-migration.md)

## 1. Motivation

[Delegated authority](../delegated-authority/1_overview.md) turned one kind of standing direction into a record: who settles what. The rest stayed prose in the operator's house file. Measured on 2026-12-07, that file is 245 lines and 16,093 bytes, and every seat is pointed at all of it. It holds 50 separate directions ([the migration table](references/house-migration.md)): 29 say how a seat acts, 2 repeat a grant, 11 are settings, vocabulary or history, and 8 repeat what the skill now does by itself.

A direction in prose has no id, no scope and no link to what it replaced. Three failures were observed in one shift:

| Observed | Cause |
| --- | --- |
| A direction on answering the tracker's decision requests was replaced by the operator, and the house file kept the earlier sentence in force. Nothing showed the two disagreed | A new direction is a new paragraph somewhere. Nothing ties it to the one it ends |
| A seat offered the operator a host permission rule that the house file says is never proposed again | The direction was in prose the seat had not re-read. No seat can ask which rules bind it |
| Seats learn a direction from a relayed message or from memory, and the wording drifts with each relay | A direction has no id to cite, so each relay restates it |

## 2. Core Concepts

| Term | Meaning |
| --- | --- |
| Rule | One standing direction on how seats act: a one-sentence statement, the seats it binds, its subject, its source |
| Subject | What a rule is about, from a short list the house declares. Rules that share a subject are the ones that can conflict |
| House catalog | The operator's file for standing withholds, rules, classes and subjects; versions 1 and 2 remain loadable, and version 3 has the version 2 shape since seat procedures were removed |
| Day rule | A rule entered during a shift. It ends with the group unless the operator keeps it by a change to the house catalog |
| Supersede | A new rule names the rule it replaces. The old one stops applying, and each seat it bound is told |
| Instead of | A rule for fewer workspaces or seats names a wider rule it replaces there. The wider rule stays in force everywhere else |
| Beside | A new rule names a rule on the same subject that stays in force. It records that the two were read together |

## 3. At a Glance

| Concern | Designed in |
| --- | --- |
| What a rule is, and what is not a rule | [2_design.md §1](2_design.md#1-what-a-rule-is) |
| The record and its fields | [2_design.md §2](2_design.md#2-the-record) |
| One house catalog for grants and rules | [2_design.md §3](2_design.md#3-one-house-catalog) |
| Which rules bind a seat, and where the seat meets them | [2_design.md §4 and §5](2_design.md#4-which-rules-bind-a-seat) |
| Supersession and the overlap check | [2_design.md §6](2_design.md#6-supersession-and-the-overlap-check) |
| Who records a rule | [2_design.md §7](2_design.md#7-who-records-a-rule) |
| Every direction in the operator's house file, placed | [references/house-migration.md](references/house-migration.md) |
| Standing rules this design proposes | [4_decisions.md](4_decisions.md) |

## Task References

No public issue or pull request is cited.
