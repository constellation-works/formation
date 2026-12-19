---
title: Formation — Seat home
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-08
status: Deprecated
feature: seat-home
doc_role: overview
stage: designing
next: Run stage 0, the trial by hand, before anything is built.
type: design
summary: Each rank in each workspace gets a standing launch folder whose permission, MCP and instruction files the operator renders from the house catalog; no session writes them.
tags: [seat-home]
paths: ["crates/formation-core/src/app/grant/**"]
related_features: [delegated-authority, rule-catalog, seat-folder, setup, role-reference]
related_artifacts: []
---

# Formation — Seat home

Won't build: Formation is in maintenance mode (admiral, 2026-12-19).

A **seat home** is the folder a seat's session is launched in: one per rank per workspace, kept from shift to shift. It holds the host's own configuration for that seat: which commands run without a prompt, which MCP servers it has, and its role instructions with the house rules written in. The operator renders every home from the house catalog with one terminal command. No session writes a home.

The operator asked for this design and approved it on 2026-12-08. Nothing here is built.

[Design](2_design.md) · [Decisions](4_decisions.md)

## 1. Motivation

A grant records who may decide. It changes nothing on the host ([authority reference](../../../../plugin/skills/formation/references/authority.md)). The host's permission settings are a second record of the same thing, kept by hand in files that every seat in a checkout shares.

| Observed on 2026-12-08, in one shift | Cause |
| --- | --- |
| The host's auto mode refused acts the seats were already granted: a captain's approval under the tracker's operator override, a sergeant's configuration edits on the owner host, a captain releasing a hold, the chief setting a configuration value. Each refusal went to the operator | A grant and the host permission for the same act are two records, and nothing ties them |
| A session started in the umbrella folder had the tracker's MCP server with operator access. A session started in a repository folder did not. What a captain could do depended on where it was started | Seats take their MCP and permission files from whatever checkout they start in |
| Every seat in one checkout reads the same local permission file | The host keeps one such file per folder, and the seats share the folder |

The count of refusals was not taken. The four kinds are from the shift's records.

On 2026-11-23 the operator chose to allow or run each refused command himself and declined a standing auto-mode rule. This design reopens that choice at his request, and [2_design.md §9](2_design.md#9-the-2026-11-23-direction) says what changes and what stays.

## 2. Core Concepts

| Term | Meaning |
| --- | --- |
| Seat home | A standing folder for one rank in one workspace on one host. A seat's session is launched there |
| Permit | A house catalog record: command prefixes and tools the host runs for a rank without asking |
| Server | A house catalog record: one MCP server definition, for the ranks that get it |
| Home apply | The operator's terminal command that renders every home from the catalog. It prints the changes and writes only with `--confirm` |
| Home check | A read-only command any seat may run. It reports each home as `current`, `stale`, `drifted` or `missing` |
| Seat folder | A different thing, already built: the seat's own files for one room ([seat folder](../../seat-folder/1_overview.md)). The seat writes it. Formation writes the home |

## 3. At a Glance

| Concern | Designed in |
| --- | --- |
| Where command lists live, and who may change them | [2_design.md §1 and §2](2_design.md#1-the-permit) |
| The home: where it is and how a seat reaches its repository | [2_design.md §3](2_design.md#3-the-home) |
| Every file Formation writes, and every file it never writes | [2_design.md §4](2_design.md#4-what-formation-writes) |
| Applying and checking | [2_design.md §5](2_design.md#5-apply-and-check) |
| Role instructions with the rules written in | [2_design.md §6](2_design.md#6-role-instructions) |
| What a home accumulates | [2_design.md §7](2_design.md#7-what-a-home-accumulates) |
| How a seat's permissions could widen, and what stops each way | [2_design.md §8](2_design.md#8-how-a-seats-permissions-could-widen) |
| The 2026-11-23 direction | [2_design.md §9](2_design.md#9-the-2026-11-23-direction) |
| Stages, starting with a trial by hand | [2_design.md §11](2_design.md#11-build) |

## Task References

No public issue or pull request is cited.
