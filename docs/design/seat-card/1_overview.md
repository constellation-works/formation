---
title: Formation — Seat card overview
owner: advisor
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: seat-card
doc_role: overview
stage: designing
next: Review and approve the seat-card design before implementing card commands and schema.
type: design
summary: Room-stored seat cards where the chief files chief-only lines once and any session prints its full card with live room state from a seat name and room.
tags: [seat-card]
paths: ["crates/formation-store/src/**", "crates/formation-core/src/app/**", "crates/formation/src/**"]
related_features: [role-reference, roster, delegated-authority, rule-catalog, seat-folder, seat-home, shift-messaging]
related_artifacts: []
---

# Formation — Seat card overview

A seat card is the startup brief every Formation seat reads on its first turn. Today the chief assembles each card by hand from `assets/seat-card.md` — retyping roster fields, querying grants and rule counts per seat, and handing the operator full multi-line blocks to paste into sessions started on other providers. This feature moves the seat card into the room store: the chief files only the lines the room does not already know, and one read-only command prints the complete card with every roster, authority, rule and context line computed live at print time.

## 1. Motivation

Three recurring costs appear whenever a shift includes operator-started sessions across Claude, Codex and Antigravity:

- **Manual copy-paste for operator-started seats.** When the operator opens a session on another provider or host, the chief prints a full card block in its chat and the operator copies and pastes it into the new chat.
- **Duplicate entry of room state.** The room already holds the applied roster (`role`, `workspace`, `model`, `effort`, `record`, `reports_to`), active grants and standing rules, yet the chief re-runs `grant list --seat` and `rule list --seat` per seat and transcribes the results into prose that goes stale on the next change.
- **Drift on mid-shift edits.** When `attention`, `order` or authority changes mid-shift, a pasted first message has no durable source in the room that a seat can re-fetch after compaction or replacement.

With room-stored cards, the operator opens any session and types one short line naming the seat and room; the session fetches its complete, current card with one command.

## 2. Core Concepts

- **Chief-written card record (`seat_card`).** The durable per-seat row in the room database holding only the lines that do not live elsewhere in the room (`title`, `unit`, `repair_mode`, `attention`, `handoff`, `open_items`, `order`, `done` and optional role-specific lines), plus revision and provenance metadata.
- **Room context and roster v3.** Optional room-wide fields added to roster version 3 (`skill`, `house_rules`, per-workspace `selector`/`repo`/`base`) plus per-seat `crew` and persisted `routes`, applied once by `formation roster apply` so every seat's card reads them live without repetition.
- **Live assembly (`card show`).** A read-only command that merges one seat's stored `seat_card` row with live roster, route, presence, authority and rule queries and renders the canonical `assets/seat-card.md` shape (or its structured JSON equivalent).

## 3. At a Glance

| Concern | Planned owner | Reference |
| --- | --- | --- |
| Schema migration and repositories | [crates/formation-store/src/](../../../crates/formation-store/src/) | [2_design.md §1–§2](2_design.md#1-stored-versus-live-lines) |
| Card write, list and assembly logic | [crates/formation-core/src/app/](../../../crates/formation-core/src/app/) | [2_design.md §3–§4](2_design.md#3-commands-and-cli-surface-std-016) |
| CLI commands and output rendering | [crates/formation/src/](../../../crates/formation/src/) | [2_design.md §3](2_design.md#3-commands-and-cli-surface-std-016) |
| Operator bootstrap across providers | [plugin/skills/formation/](../../../plugin/skills/formation/SKILL.md) | [2_design.md §5](2_design.md#5-how-a-session-obtains-its-card) |
| Affected designs and skill files | [docs/design/](../FEATURES.md) | [2_design.md §6](2_design.md#6-changes-to-existing-designs-and-skill-files) |

## Task References

No public issue or pull request is cited.
