---
title: Formation — Terminal output decisions
owner: claude
created_date: 2026-11-28
updated_date: 2026-11-28
status: Draft
feature: terminal-output
doc_role: decisions
summary: Proposed standing rules for human tables and times, and the open choice on piped status.
---

# Formation — Terminal output decisions

Every entry is proposed with the [design](2_design.md) and takes effect only when the operator approves it.

## A table fits the terminal by cutting prose only

**Recorded:** 2026-11 · proposal, not built

### Context

`STD-01@4 §R14` says a cell never wraps and `§R15` says how a cut value is marked. Neither says a table must be made to fit. `mail log` met both while each row filled five terminal lines, because the terminal did the wrapping.

### Decision

Every column of a human table is declared fixed, number or prose. On a terminal, prose columns share the width the others leave and are cut at the tail with one `…`. A fixed cell is never cut: when the fixed columns alone are too wide, declared optional columns are dropped from the right and named on stderr. With no known width, nothing is cut. A new table declares its column kinds or it is not done.

The alternatives were to cut prose to a fixed length, which wastes a wide terminal and wraps a narrow one, and to wrap a long cell inside its column, which makes a row several lines.

### Consequences

- A list prints one line per record at any width.
- Cost: a reader sees less of each first line on a narrow terminal and opens `mail show` for the rest. A command with many fixed columns has to choose which are optional.

## One short time in every human view

**Recorded:** 2026-11 · proposal, not built

### Context

Lists printed full RFC 3339 stamps, 20 columns each. `roster list` printed three per row. `status` already prints `HH:MM` or `MM-DD HH:MM`.

### Decision

A human view prints a time in the one form `status` uses, in UTC, and never mixes it with another. The full stamp stays in JSON. The alternative was an age (`3m`, `5h`) for when a seat was last seen: it reads faster, but it is a second form, and `held` already says whether a seat is present now.

### Consequences

- Times line up down a column and across screens.
- Cost: seconds are not shown, and today's rows show no date. A reader who needs either reads `--json`.

## Piped status and the 120-column cut

**Recorded:** 2026-11 · open, the operator's choice

### Context

`status` cuts its recent mail to 120 columns when it knows no width, which is the case through a pipe. `STD-01@4 §R15` says a view with no known width does not cut. Seats read `status` through a shell, so the cut also bounds what a seat reads.

### Decision

Open. Recommended: remove the cut, so the piped form follows `§R15`, and let `--recent` bound the text. Keeping the cut is a deviation from `STD-01@4 §R15` and is recorded here if chosen.

### Consequences

- Removing it: a piped `status` prints each recent first line whole.
- Cost: a seat that pipes `status` reads up to five whole first lines per call.
