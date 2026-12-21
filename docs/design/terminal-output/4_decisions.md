---
title: Formation — Terminal output decisions
owner: claude
created_date: 2026-11-28
updated_date: 2026-11-29
status: Accepted
feature: terminal-output
doc_role: decisions
summary: Standing rules for human tables and times, the shared kit as their one implementation, and the removal of the piped status cut.
---

# Formation — Terminal output decisions

The operator approved every entry with the [design](2_design.md) on 2026-11-28, and the entry on optional columns on 2026-11-29. Every entry is built: step 1 of the [build](1_overview.md#6-build) took the shared kit, and step 4 applied the optional columns.

## A table fits the terminal by cutting prose only

**Recorded:** 2026-11 · approved, built

### Context

`STD-01@4 §R14` says a cell never wraps and `§R15` says how a cut value is marked. Neither says a table must be made to fit. `mail log` met both while each row filled five terminal lines, because the terminal did the wrapping.

### Decision

Every column of a human table is declared fixed, number or prose. On a terminal, prose columns share the width the others leave and are cut at the tail with one `…`. Fixed cells keep their full values except in the approved cases of an [oversized leading fixed cell](#oversized-leading-fixed-cell) and [remaining fixed-column overflow](#remaining-fixed-column-overflow). When the fixed columns alone are too wide, declared optional columns are dropped in the [order each list states](#each-list-states-which-columns-it-loses-first) and named on stderr. With no known width, nothing is cut. A new table declares its column kinds or it is not done.

The alternatives were to cut prose to a fixed length, which wastes a wide terminal and wraps a narrow one, and to wrap a long cell inside its column, which makes a row several lines.

### Consequences

- A list prints one line per record at any width.
- Cost: a reader sees less of each first line on a narrow terminal and opens `mail show` for the rest. A command with many fixed columns has to choose which are optional.

## One short time in every human view

**Recorded:** 2026-11 · approved, built

### Context

Lists printed full RFC 3339 stamps, 20 columns each. `roster list` printed three per row. `status` already prints `HH:MM` or `MM-DD HH:MM`.

### Decision

A human view prints a time in the one form `status` uses, in UTC, and never mixes it with another. The full stamp stays in JSON. The alternative was an age (`3m`, `5h`) for when a seat was last seen: it reads faster, but it is a second form, and `held` already says whether a seat is present now.

### Consequences

- Times line up down a column and across screens.
- Cost: seconds are not shown, and today's rows show no date. A reader who needs either reads `--json`.

## Tables and the terminal decision come from the shared kit

**Recorded:** 2026-11 · approved, built

### Context

The design first said to build one table writer and one width and colour resolver inside Formation. The shared kit already has both in `cw-cli`, and the operator's other command lines render with it. Formation pinned the kit's storage and base crates but not `cw-cli`, and had five table writers of its own.

### Decision

Formation takes `cw-cli`, with the kit crate that captures the environment for it, at the kit revision it already pins. Tables, width and colour come from the kit. Formation keeps its own output mode, because mail's piped form is JSON and `FORMATION_FORMAT` has its own values, and passes the resolved mode to the kit as the requested format. A table rule the kit lacks is added to the kit and reaches Formation by a revision bump. It is never written as a local writer.

The alternative was the first design: a writer in `output/common`. It would have been a second implementation of the same rules, drifting from the one the other command lines use.

### Consequences

- One implementation of the table rules across the operator's command lines.
- Cost: a view waits for the kit when the kit lacks a rule, as the empty and optional columns did until a revision bump brought them. Formation also takes two more kit crates, and must always pass the kit an explicit format, since the kit would read `FORMATION_FORMAT=human` as an unknown value.

## Each list states which columns it loses first

**Recorded:** 2026-11 · approved, built

### Context

The design said optional columns are dropped from the right. That put a table's column order in charge of what a reader loses: `roster list` would have lost `WORKSPACES` before `CLOSED BY`, because `WORKSPACES` sits further right. The first fix considered was to reorder each table so its least-needed columns sat rightmost.

### Decision

Each list declares its optional columns to the kit with the order they are left out in, and no table is reordered. The kit leaves them out, in that order, while prose would be cut below 20 columns or the table is wider than the terminal, and after them leaves out further columns from the right, so a table never runs past the terminal. The [design](2_design.md#optional-columns) holds the order for each list.

The declared priority follows [STD-01@6 §R37](../../standards/STD-01-cli-surface/STD-01.md): a command drops the columns it declared optional in the order it declares for them, the rightmost first among columns with the same order, and names them on stderr. Its fixed-cell rule has Formation exceptions for an [oversized leading fixed cell](#oversized-leading-fixed-cell) and [remaining fixed-column overflow](#remaining-fixed-column-overflow). §R37 starts those drops when the fixed columns alone are wider than the terminal. Starting them while prose would be cut below 20 columns is a rule of the kit.

The alternative, reordering the tables, would have tied what a table looks like at full width to what it must lose at 80 columns, in every command line that uses the kit.

### Consequences

- Every list fits an 80-column terminal, and a reader keeps the columns the list is opened for.
- Cost: on a narrow terminal a reader sees fewer columns and reads stderr, a detail command or the JSON for the rest. Each new column of a list needs a decision on whether it is optional and where it falls in the order.

## Oversized leading fixed cell

**Recorded:** 2026-11-29 · approved, built

### Context

A single fixed value can be wider than the terminal. Formation accepts 96-character seat names, which cannot fit on one row in an 80-column terminal.

### Decision

The operator approved a Formation exception to [STD-01@6 §R37](../../standards/STD-01-cli-surface/STD-01.md#tables). When a table with a known terminal width has only its leading fixed column left and that column alone is still too wide, the shared kit shortens it with one `…` to keep the row on one line. JSON and output without a known width keep the full value.

### Consequences

- A displayed fixed value that fits the terminal by itself stays whole.
- An 80-column pseudo-terminal check of [PR #125](https://github.com/constellation-works/formation/pull/125) showed 79 characters and an ellipsis for a valid 96-character roster seat. `roster show --json` returned all 96 characters.

## Remaining fixed-column overflow

**Recorded:** 2026-11-29 · approved, built

The operator approved a Formation exception to [STD-01@6 §R37](../../standards/STD-01-cli-surface/STD-01.md#tables): if the table still exceeds the known width after declared optional columns are dropped, the kit drops further rightmost columns and names all omissions on stderr. JSON retains all fields. At 80 columns, two valid 45-character seats cause `mail log` to omit TO and `mail log --threads` to omit SEATS and COUNT. An independent macOS release-binary check recorded widths 61 and 14 respectively and confirmed both complete names in JSON. Readers can use JSON or a wider terminal to recover omitted values.

## Piped status and the 120-column cut

**Recorded:** 2026-11 · approved, built

### Context

`status` cuts its recent mail to 120 columns when it knows no width, which is the case through a pipe. `STD-01@4 §R15` says a view with no known width does not cut. Seats read `status` through a shell, so the cut also bounds what a seat reads.

### Decision

Remove the cut, so the piped form follows `§R15`, and let `--recent` bound the text. The alternative was to keep the cut for cost and record it as a deviation from `STD-01@4 §R15`.

### Consequences

- A piped `status` prints each recent first line whole.
- Cost: a seat that pipes `status` reads up to five whole first lines per call.
