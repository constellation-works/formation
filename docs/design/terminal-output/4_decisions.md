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

The operator approved every entry with the [design](2_design.md) on 2026-11-28. None is built yet.

## A table fits the terminal by cutting prose only

**Recorded:** 2026-11 · approved, not built

### Context

`STD-01@4 §R14` says a cell never wraps and `§R15` says how a cut value is marked. Neither says a table must be made to fit. `mail log` met both while each row filled five terminal lines, because the terminal did the wrapping.

### Decision

Every column of a human table is declared fixed, number or prose. On a terminal, prose columns share the width the others leave and are cut at the tail with one `…`. A fixed cell is never cut: when the fixed columns alone are too wide, declared optional columns are dropped from the right and named on stderr. With no known width, nothing is cut. A new table declares its column kinds or it is not done.

The alternatives were to cut prose to a fixed length, which wastes a wide terminal and wraps a narrow one, and to wrap a long cell inside its column, which makes a row several lines.

### Consequences

- A list prints one line per record at any width.
- Cost: a reader sees less of each first line on a narrow terminal and opens `mail show` for the rest. A command with many fixed columns has to choose which are optional.

## One short time in every human view

**Recorded:** 2026-11 · approved, not built

### Context

Lists printed full RFC 3339 stamps, 20 columns each. `roster list` printed three per row. `status` already prints `HH:MM` or `MM-DD HH:MM`.

### Decision

A human view prints a time in the one form `status` uses, in UTC, and never mixes it with another. The full stamp stays in JSON. The alternative was an age (`3m`, `5h`) for when a seat was last seen: it reads faster, but it is a second form, and `held` already says whether a seat is present now.

### Consequences

- Times line up down a column and across screens.
- Cost: seconds are not shown, and today's rows show no date. A reader who needs either reads `--json`.

## Tables and the terminal decision come from the shared kit

**Recorded:** 2026-11 · approved, not built

### Context

The design first said to build one table writer and one width and colour resolver inside Formation. The shared kit already has both in `cw-cli`, and the operator's other command lines render with it. Formation pinned the kit's storage and base crates but not `cw-cli`, and had five table writers of its own.

### Decision

Formation takes `cw-cli`, with the kit crate that captures the environment for it, at the kit revision it already pins. Tables, width and colour come from the kit. Formation keeps its own output mode, because mail's piped form is JSON and `FORMATION_FORMAT` has its own values, and passes the resolved mode to the kit as the requested format. A table rule the kit lacks is added to the kit and reaches Formation by a revision bump. It is never written as a local writer.

The alternative was the first design: a writer in `output/common`. It would have been a second implementation of the same rules, drifting from the one the other command lines use.

### Consequences

- One implementation of the table rules across the operator's command lines.
- Cost: two views wait for the kit. `RE` always prints in `mail log`, and `request list` cuts only its prose columns, until the kit can leave out an empty column and drop an optional one. Formation also takes two more kit crates, and must always pass the kit an explicit format, since the kit would read `FORMATION_FORMAT=human` as an unknown value.

## Piped status and the 120-column cut

**Recorded:** 2026-11 · approved, not built

### Context

`status` cuts its recent mail to 120 columns when it knows no width, which is the case through a pipe. `STD-01@4 §R15` says a view with no known width does not cut. Seats read `status` through a shell, so the cut also bounds what a seat reads.

### Decision

Remove the cut, so the piped form follows `§R15`, and let `--recent` bound the text. The alternative was to keep the cut for cost and record it as a deviation from `STD-01@4 §R15`.

### Consequences

- A piped `status` prints each recent first line whole.
- Cost: a seat that pipes `status` reads up to five whole first lines per call.
