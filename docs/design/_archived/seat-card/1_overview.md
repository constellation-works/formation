---
title: Formation — Seat card from the room
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-31
last_validated: 2026-12-10
status: Deprecated
feature: seat-card
doc_role: overview
stage: building
next: Build stage 1: roster version 3, the card record, `card set` and `card show`.
type: design
summary: The chief files a seat's hand-written card lines to the room once, one command prints the whole card with the room's own values read live, and a session takes its seat from one typed line.
tags: [seat-card]
paths: ["crates/formation-core/src/app/card/**", "crates/formation/src/command/card/**", "crates/formation-store/src/driver/sqlite/schema/card.rs"]
related_features: [role-reference, roster, delegated-authority, rule-catalog, seat-home, seat-folder, admiral-seat, shift-messaging]
related_artifacts: []
---

# Formation — Seat card from the room

Replaced by the brief on a roster entry in [platoon-command](../../0-formation/references/released-cli.md#5-command-surface).

The operator approved this design on 2026-12-10. Nothing here is built.

A seat card is the first message of every seat: who it is, where it works, whom it reports to, what it may settle and what it is ordered to do. Today the chief fills it by hand and somebody pastes it. This design keeps the card's structure and moves it into the room. The chief files the lines only it knows, once. `formation card show <seat>` prints the whole card, taking every value the room already holds from the room at that moment. A session takes its seat from one typed line, `formation seat <seat> <room>`, on Claude, Codex or Antigravity.

## 1. Motivation

On 2026-12-10 the chief handed the admiral two filled cards, for advisors he was starting himself on Codex and on Antigravity. He copied each block out of the chief's chat and pasted it into the new session, and asked for it to be automated while keeping the card's structure.

Filling those cards cost the chief more than the paste cost him:

- It retyped each seat's record, workspace, model and parent. The applied roster already held all four.
- It ran `formation grant list --seat` and `formation rule list --seat` once per seat and copied the results onto the `settles` and `rules` lines. Both go stale at the next grant or rule change, and the card that carries them is pasted once.
- A seat keeps its card as a file it wrote on its first turn. When the chief rewrites a line later, such as `attention` after a standing seat is handed back, that file is out of date until someone tells the seat.

## 2. Core Concepts

- **Room line.** A card line whose value the room holds: the seat's role, workspace and repository, record and crew, model and effort, parent, allowed recipients, effective settles list and rule count, and the room's skill and house-rules paths. It is read when the card is printed and never stored on the card.
- **Filed line.** A card line only its writer knows: title, unit, attention, order, handoff and the rest. The room stores it under the seat's name.
- **One source per line.** Every line is a room line or a filed line. A filed line cannot carry a room line's label.
- **The seat line.** `formation seat <seat> <room>`, the one line a person or a parent seat gives a new session. The skill turns it into `formation card show`.

## 3. At a Glance

| Concern | Where it is settled |
|---------|------|
| Which lines are stored and which are read live | [2_design.md §1](2_design.md#1-what-a-card-is-made-of) |
| Roster version 3, the card record and their schema step | [2_design.md §2](2_design.md#2-the-roster-and-the-record) |
| `card set` and `card show`, their outputs and refusals | [2_design.md §3](2_design.md#3-commands) |
| Who may write a card | [2_design.md §4](2_design.md#4-who-may-write-a-card) |
| How a session on each provider gets its card | [2_design.md §5](2_design.md#5-how-a-session-gets-its-card) |
| A card changed under a running seat | [2_design.md §6](2_design.md#6-a-card-that-changes-under-a-running-seat) |
| The designs and skill files whose card lines change | [2_design.md §7](2_design.md#7-what-changes-elsewhere) |
| The four standing rules | [4_decisions.md](4_decisions.md) |

## Task References

No public issue or pull request is cited.
