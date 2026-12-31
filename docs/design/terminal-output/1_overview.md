---
title: Formation — Terminal output overview
owner: claude
created_date: 2026-11-28
updated_date: 2026-12-30
status: Accepted
feature: terminal-output
doc_role: overview
stage: building
next: Colour the tables and put the thread `--full` bodies under their rows, as the design says.
summary: Every read command renders through one table writer that fits the terminal, shows short times and keeps mail log rows on one line.
---

# Formation — Terminal output overview

Today roster views show the seats in a group. The unbuilt [standing-groups design](../standing-groups/2_design.md) would also show the duties and rules that apply to each seat and where they came from.

The operator approved this design on 2026-11-28. All four build steps are built: `status`, `mail log`, `mail inbox`, `mail show`, `mail who`, `mail sent`, the roster views, `watch list`, `grant list` and the request views use the shared output conventions, and each list leaves out its empty and optional columns on a terminal. Table colour and threaded full-body placement remain to be built ([design](2_design.md)). It extends to every read command the changes `formation status` got for its recent mail: short times, aligned seats and text cut to the terminal's width. The [design](2_design.md) holds the rules and a before and after for each command, and the [decisions](4_decisions.md) hold the choices a later table must follow.

Sections that record observations, decisions, trials and builds keep the names of their time. The [names table](../0-formation/1_overview.md#names-in-older-records) gives today's names.

## 1. Motivation

The operator reads Formation from a terminal, and most of its lists are hard to read there.

| Observed | Cause |
| --- | --- |
| 2026-11-28: a `mail log` row filled five terminal lines at about 190 columns, so the columns could not be followed down the screen | `FIRST LINE` prints the whole first line of the body. No column is cut to the terminal's width, so the terminal wraps the row |
| The same table spent 20 columns on each time and up to 38 on `ID` | Times print as full RFC 3339 stamps. `ID` is the sender's retry key, which a reader of the log does not use |
| A watch's mail put `formation-0-capt (watch formation-attention)` in `FROM`, 44 columns wide | The reader seat and the watch are both printed in one cell |
| `mail who` left-aligns its counts, `mail sent` right-aligns its receipts and `mail log` left-aligns them | Each renderer (`mail`, `watch`, `grant`, `roster`, `request`) has its own table writer |
| `roster show` prints `chief  chief  —  opus  high  record-id  held, 0 unread` | Six fields with no header, and `—` for an absent value where every table prints `-` |
| `roster list` prints its `SEATS` header away from its cells | The header is padded as text and the cells as numbers |
| `mail inbox` and `mail show` break a body in the middle of a word | The body is printed unwrapped and the terminal breaks it |
| `status` reads the terminal's width and `NO_COLOR` inside its own renderer | No shared place resolves them. STD-01@4 §R17 asks for exactly one |

Each of these passed review, because the adopted standard does not say a table must fit the terminal ([Standards](#5-standards)).

## 2. Goal

- A list row is one terminal line at any width, on every read command.
- A time, a count, an absent value and a seat look the same on every screen.
- One table writer and one resolver for width and colour, used by every renderer including `status`. Both come from the shared kit the operator's other command lines already use.

Out of scope: any change to JSON output, to the piped default of a command, to what a command reads or who may read it, to hook delivery text (a session reads it, not a person), and to the one-line confirmations of the writing commands.

## 3. Core Concepts

- **Column kind.** Every table column is fixed (a name, a state, a time), a number, or prose. Prose can be shortened. A leading fixed cell can also be shortened under the [R37 exception](4_decisions.md#oversized-leading-fixed-cell).
- **Width.** One resolver gives the terminal's width, or none. With none, nothing is cut.
- **Short time.** The one form a time takes in a human view: `HH:MM` today, `MM-DD HH:MM` earlier this year, `YYYY-MM-DD` before that, in UTC.
- **Optional column.** A column a list may leave out on a narrow terminal, in an order the list states. A detail command or the JSON still carries it.

## 4. At a Glance

| Concern | File today | After |
| --- | --- | --- |
| Table writing | one writer each in `mail.rs`, `watch.rs`, `grant.rs`, `roster.rs` and `request.rs` under [`crates/formation/src/output/`](../../../crates/formation/src/output) | the kit's `Table` (`cw-cli`) |
| Width and colour | read inside [`output/status.rs`](../../../crates/formation/src/output/status.rs) | the kit's `Terminal` (`cw-cli`) |
| Short time and body wrapping | functions in `output/status.rs` | the same functions in `output/common` |
| Output mode | [`output/common/mode.rs`](../../../crates/formation/src/output/common/mode.rs) | unchanged; its result is passed to the kit as the requested format |

## 5. Standards

STD-01@4 §R14 says a cell never wraps, and §R15 says how a cut value is marked. Neither says a table must be made to fit, so a table wider than the terminal met both rules while the terminal wrapped it. Nothing in the standard covers how a time reads in a human view.

The canon has since taken [rules 1 and 3](2_design.md#1-house-rules): the adopted [STD-01@6](../../standards/STD-01-cli-surface/STD-01.md) holds the fit of a table, with a declared order for its optional columns, as §R37, and the short time as §R38. The design's wording adds the kit's detail, such as the 20-column trigger.

## 6. Build

Four steps, each landing alone, all built:

1. Take `cw-cli`, move the short time and the body wrapping into `output/common`, and move `status` and `mail log` onto the kit's table and terminal decision.
2. `mail inbox`, `mail show`, `mail who` and `mail sent`.
3. `roster show`, `roster list`, `watch list`, `grant list`, `request list` and `request show`.
4. On the kit's rules for empty and optional columns: `RE` leaves `mail log` when no row is a reply, and each list leaves out its optional columns, in its stated order, on a narrow terminal.
