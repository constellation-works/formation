---
title: Formation — Seat card from the room — Decisions
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-21
last_validated: 2026-12-10
status: Deprecated
feature: seat-card
doc_role: decisions
type: design
summary: Four standing rules for the seat card: one source per line, the session fetches its card, the reporting line decides who writes, and card input is the card's own text.
tags: [seat-card]
paths: ["crates/formation-core/src/app/card/**", "crates/formation/src/command/card/**", "crates/formation-store/src/driver/sqlite/schema/card.rs"]
related_features: [role-reference, roster, delegated-authority, rule-catalog, admiral-seat, shift-messaging]
related_artifacts: []
---

# Formation — Seat card from the room — Decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The operator approved the four entries below with the [design](2_design.md) on 2026-12-10. Each is a standing rule: it settles cases the design has not seen.

## Every card line has one source

**Recorded:** 2026-12 · the seat-card design proposal
**Principles:** `CP-3`, `CP-6` over `CP-4`: two more lines on the card are cheaper than one line with two owners

### Context

A card filled by hand repeats values the room already holds: the record, the model, the parent, the settles list and the rule count. The copy is right when it is written and wrong after the next roster apply or grant. The alternative was to store the card as the chief wrote it, room values included, and refresh the stored copy when the room changes.

### Decision

Each card line is a room line or a filed line, and never both. A value the room holds is read when the card is printed and is not stored on the card. A filed line cannot use a room line's label. When a later feature puts a new value in the room, its card line becomes a room line and its label is reserved.

### Consequences

- A card cannot disagree with the roster, the grants or the rules.
- `record` and `crew`, and `workspace` and `repo`, are separate lines, so each is left out on its own when the roster lacks it.
- A fact about the room, or about a seat's place in it, goes on the roster. Only what the seat above writes for the day is filed. Crew, repository and base, `may message` and the two paths became roster fields this way, in version 3 of the format.
- Cost: a new room line is a roster format change, and a room whose roster predates it prints without that line until the roster is applied again.

## A session fetches its card

**Recorded:** 2026-12 · the seat-card design proposal
**Principles:** `CP-5`, `CP-3` over `CP-4`: one command in a session's first turn, against a second delivery route nobody has run on one host

### Context

A new session needs its card on its first turn. A host hook could deliver it: the prompt hook would match the typed seat line and inject the card. The hooks act for a session that has joined a seat, and a new session has joined none, so the hook would have to parse the typed text to learn the seat. The hook path has delivered mail in live Claude and Codex chats. It has not run in a live Antigravity conversation.

### Decision

A session obtains its card by running `formation card show`, told to by the skill when its first message is the seat line. No hook reads a prompt to find a seat, and no hook injects a card. A way to deliver a card without the session's own command is added only after it has been run on the exact host it is claimed for.

### Consequences

- One route on three hosts, needing a shell and the binary.
- The same command prints the card again after a compaction.
- Cost: Formation cannot tell whether a session fetched its card, and a session that ignores the skill's entry step starts with one line and no card. A hook would have put the card in front of it regardless.

## The reporting line decides who writes a card

**Recorded:** 2026-12 · the seat-card design proposal
**Principles:** `CP-1`, `CP-9`

### Context

A card carries a seat's order. Formation cannot prove a caller, so any rule about who writes one is a signal. The choices were the chief alone, any joined seat, or the roster's reporting line. Captains fill the cards of their own units today.

### Decision

A seat may set the card of a seat below it on the reporting line, and the admiral may set any. No seat sets its own. Write access to a later per-seat record that carries direction follows the same line, unless that record needs a grant.

### Consequences

- The chief files every card and a captain files its unit's, with no rank named in the rule.
- A seat cannot rewrite its own order.
- Cost: the chief's own card can be written only from a terminal, and a seat that sees a wrong line on its card must ask the seat above it. A session that passes `--as` gets past the rule; the audit event is the only trace.

## Card input is the card's own text

**Recorded:** 2026-12 · the seat-card design proposal
**Code anchors:** `crates/formation-core/src/app/card/` (not built)
**Principles:** `CP-4`, `CP-7`

### Context

`roster apply` and `house load` take a versioned JSON document on stdin. A reader of `card set` would expect the same. A card's filed lines are sentences with backticks and quotation marks in them, written by a model in a shell, and nothing but a seat reads them.

### Decision

`card set` reads `label: text` lines, the form the card is printed in. It applies the lines it is given and leaves the rest. A record whose content is prose for a seat to read, with no field a command queries, takes its text form as input; a record a command reads fields from takes JSON.

### Consequences

- Filing a card is typing the lines the chief types today, without the lines the room knows.
- One command both files a card and changes one line of it.
- Cost: a value is a single line, and the input has no version field. A later change to the line grammar has to stay readable by the old form or refuse it by name.

## Task References

No public issue or pull request is cited.
