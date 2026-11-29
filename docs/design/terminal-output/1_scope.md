---
title: Formation — Terminal output
owner: claude
created_date: 2026-11-28
updated_date: 2026-11-28
status: Draft
feature: terminal-output
doc_role: scope
summary: Every read command renders through one table writer that fits the terminal, shows short times and cuts only prose, so a mail log row is one line again.
stage: idea
next: The operator reviews this scope; on approval, build the shared writer and move `mail log` onto it.
---

# Formation — Terminal output

A proposal. Nothing here is built. It extends to every read command the changes `formation status` got for its recent mail: short times, aligned seats, text cut to the terminal's width.

## Problem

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

Each of these passed review, because the adopted standard does not say a table must fit the terminal ([Standards](#standards)).

## Goal

- A list row is one terminal line at any width, on every read command.
- A time, a count, an absent value and a seat look the same on every screen.
- One table writer and one resolver for width and colour, used by every renderer including `status`.

Out of scope: any change to JSON output, to the piped default of a command, to what a command reads or who may read it, to hook delivery text (a session reads it, not a person), and to the one-line confirmations of the writing commands.

## Shape

### House rules

These hold for every human view. Each exists because of a row in the table above.

1. **A table fits the terminal.** Each column is declared fixed, number or prose. Fixed and number columns keep their natural width. Prose columns share what is left and are cut at the tail with one `…`. When the fixed columns alone are wider than the terminal, optional columns are dropped from the right, in an order the command declares, and stderr names them.
2. **No width, no cut.** The width comes from `COLUMNS`, then from the terminal. When neither gives one, nothing is cut. Piped and JSON output are never cut.
3. **One short time.** `HH:MM` for today, `MM-DD HH:MM` for earlier this year, `YYYY-MM-DD` before that, all UTC. This is the form `status` uses now. The full stamp stays in JSON.
4. **Numbers are right-aligned and an absent value is `-`,** in every table.
5. **A column that is empty in every row is left out** on a terminal. The piped form keeps every column, so `cut -f` positions do not move.
6. **A message reads `from → to` and carries its receipt as `#n`,** as on the status screen. A watch's mail shows the watch as its sender: `watch <name>`.
7. **Text a person reads in full is wrapped at word boundaries** to the terminal's width, with its indent kept on every line.
8. **Colour follows `status`:** dim header and times, one stable colour per seat, and a state's role from one table. It is decided in the shared resolver and carries no meaning of its own.

### `mail log`

Now, at 190 columns, one envelope:

```
TIME                  FROM       TO         STATE      RECEIPT  RE  ID                    FIRST LINE
2026-11-29T02:51:43Z  0-chief    0-advisor  delivered  76       -   chief-wake-0249-gaps  0-chief wake 02:49Z (<task>). Four task-filing gaps in ws_orbit merges since 00:49Z. Same terms as rece
ipt 73: if you think one deserves a rule, send me its wording and I'll put it to the operator; don't land it. (1) Red base: briefs requiring 'goldens or budgets unchanged' say nothing for when
 base CI is already red on one. The implementer trimmed out-of-scope descriptions and a golden, then reported 'goldens unchanged'. Its edits should have stopped it, or been listed as deviation
```

Proposed, at 120 columns:

```
RECEIPT  TIME         FROM                       TO                STATE      RE  FIRST LINE
     76  02:51        0-chief                    0-advisor         stored      -  0-chief wake 02:49Z (<task>). Four task-f…
     75  02:42        watch formation-attention  formation-0-capt  delivered   -  formation-attention | held_ready | high |…
     74  02:25        0-chief                    scribe-0-capt     acked       -  The operator, ~02:30Z in my chat: "I thin…
     68  11-28 23:37  0-advisor                  0-chief           acked      67  Done: verified the merge with the spec an…
```

- **The receipt leads,** because it is what `mail show <receipt>` takes. `RE` is left out when no listed envelope is a reply (rule 5).
- **`ID` leaves the table.** It stays in JSON and in `mail show`. It was the widest fixed column and is the sender's retry key.
- **`FIRST LINE` is the one prose column** and takes the width that is left. `--full` still prints whole bodies, wrapped under the row (rule 7).
- **`--threads`** gets the same treatment, and gains a leading `RECEIPT` column holding the first envelope's receipt. Today a thread row has no value `mail show` accepts.

### `mail inbox` and `mail show`

Now:

```
Receipt 72 from 0-chief (id chief-wake-0049-gaps)
Sent 2026-11-29T00:52:26Z, delivered 2026-11-29T03:30:53Z
  0-chief wake 00:49Z (<task>). Three task-filing gaps seen in today's ws_orbit merges, for the advisor brief or on-call-proced
ure-authoring if you agree: (1) A wording task that changes what an agent is told shipped before the slice that builds the rout
```

Proposed:

```
#72  00:52  0-chief → 0-advisor  delivered 03:30  id chief-wake-0049-gaps
  0-chief wake 00:49Z (<task>). Three task-filing gaps seen in today's ws_orbit merges, for the advisor brief or
  on-call-procedure-authoring if you agree: (1) A wording task that changes what an agent is told shipped before the
  slice that builds the route it describes.

#73  00:52  0-chief → 0-advisor  delivered 03:30  id chief-wake-0049-gaps-fix
  Correction to receipt 72: don't land these yourself.
```

- **One header line per envelope,** in the order of a log row: receipt, time, seats, state, then the id. A reply adds `re #67` before the id.
- **The body is wrapped** (rule 7). `mail show` prints its thread the same way, oldest first.

### `mail who` and `mail sent`

Now:

```
SEAT              UNDELIVERED  UNACKNOWLEDGED  HELD  SEEN
0-advisor         0            3               yes   2026-11-29T03:31:31Z
0-aide            1            1               no    2026-11-28T21:50:54Z
admiral           0            0               -     -
```

Proposed:

```
SEAT       HELD  SEEN         UNDELIVERED  UNACKNOWLEDGED
0-advisor  yes   03:31                  0               3
0-aide     no    11-28 21:50            1               1
admiral    -     -                      0               0
```

`mail sent` becomes `RECEIPT  TIME  TO  STATE  ID`, the log's order. It keeps `ID`, because a sender reads this list to find the key of a send it may retry.

### `roster show`

Now:

```
room show-room, active, roster applied 2026-11-28T15:26:02Z by chief
admiral
└─ chief  chief  —  opus  high  record-id  held, 0 unread
   └─ worker  worker  —  —  —  —  not joined
not on the roster: extra (seen never, 1 unread)
```

Proposed:

```
room show-room, active, roster applied 15:26 by chief
SEAT          RANK    WORKSPACE  MODEL  EFFORT  RECORD     PRESENCE    UNREAD
admiral       -       -          -      -       -          -                -
└─ chief      chief   -          opus   high    record-id  held             0
   └─ worker  worker  -          -      -       -          not joined       -
not on the roster
extra         -       -          -      -       -          never seen       1
```

- **The tree stays in the first column** and the six fields get a header and aligned cells.
- **`PRESENCE` is one of** `held`, `seen <time>`, `never seen`, `not joined`.
- **A room with no roster** prints `SEAT  PRESENCE  UNREAD` for its joined seats. Today that view is a different, unaligned list.

### `roster list`, `watch list`, `grant list`, `request list`

- **`roster list`:** short times in `OPENED`, `CLOSED` and `LAST SEEN`, and `SEATS` aligned as text under its header.
- **`watch list`:** short times in `LAST READ` and in the reader line (`reader formation-0-capt, pid 11065, last beat 03:31`). Nothing else changes: it is the one table that already follows the rules.
- **`grant list`:** `LIMIT` becomes a prose column. The other columns are unchanged.
- **`request list`:** `ASK` and `LIMIT` become prose columns. `OPTIONS`, `RECOMMEND`, `GRANT` and `LIMIT` are the optional columns, dropped in that order from the right when the terminal is narrow. `request show` prints all of them.

### `request show`

Now `Request: <request>`, `State: settled`, `Asker: app-captain` and ten more lines, each a capitalized label with its value directly after. Proposed is the label column `status` uses:

```
request   <request>, settled
asker     app-captain
class     land (app)
record    reviewed-change
opened    11-28 21:12, updated 21:40
ask       Land the reviewed change?
            a  Land
            b  Wait
advice    asker recommends a
settled   a, by app-captain at 21:40 (grant catalog)
```

A blocking request says `blocking` on the first line. One that is not says nothing.

### One writer, one resolver

- **`output/common` gains a table writer** that takes the column kinds of rule 1 and the resolved width. The five hand-written writers are removed.
- **`output/common` gains the width and colour resolver** STD-01@4 §R17 asks for. `status` stops reading the terminal itself.
- **The short time is one function,** moved out of `status`.

### `status`

One change. Its recent mail falls back to 120 columns when no width is known, which cuts piped output against STD-01@4 §R15. Under rule 2 the piped form prints each first line whole. If a seat reading `status` through a shell should keep the 120-column cut for cost, that is a recorded deviation and the operator's choice ([Open question](#open-question)).

### Compatibility

- JSON is unchanged, and so is each command's piped default. A script that parses output is unaffected.
- The human tables change shape, and their goldens change with them.
- `FORMATION_FORMAT=human` through a pipe prints the human view with no cut, because a pipe has no width.

### Passed over

| Alternative | Why not |
| --- | --- |
| Cut `FIRST LINE` to a fixed 60 columns | It wastes a wide terminal and still wraps a narrow one. The width has to come from the terminal |
| Wrap long cells inside their column | A row is then several lines, and the count of lines no longer equals the count of envelopes (STD-01@4 §R14) |
| Print ages (`3m`, `5h`) where a seat was last seen | A second time format. `held` already says whether a seat is present now |
| Fix `mail log` alone | The other tables carry the same stamps and their own writers, and the next table added would repeat the fault |
| Take a table library | Five small writers become one of about the same size. A dependency is not needed for it |

## Standards

STD-01@4 §R14 says a cell never wraps, and §R15 says how a cut value is marked. Neither says a table must be made to fit, so a table wider than the terminal met both rules while the terminal wrapped it. Nothing in the standard covers how a time reads in a human view.

Rules 1 and 3 above are proposed to the canon as additions to STD-01, through its intake. If the canon takes them, this scope cites them and drops its own wording. Until then they are local rules and deviate from nothing.

## Open question

Does piped `status` keep its 120-column cut? Recommended: no. The cut is the only place a piped form loses text, and `--recent` already bounds how much a seat reads.

## Build

Three steps, each landing alone:

1. The shared table writer, the width and colour resolver and the short-time function, with `status` and `mail log` moved onto them.
2. `mail inbox`, `mail show`, `mail who` and `mail sent`.
3. `roster show`, `roster list`, `watch list`, `grant list`, `request list` and `request show`.

## Verification

- **One line per row:** at pinned widths of 80, 120 and 200 columns, each list prints as many body lines as it has records, and no line is wider than the width.
- **No cut without a width:** with no width, each list prints every value whole.
- **Goldens:** each human view has a fixture at one pinned width. JSON fixtures do not change.
- **Colour:** with `NO_COLOR` set, or through a pipe, no view prints an escape.

Unresolved: a terminal narrower than a table's fixed columns still wraps once every optional column is dropped. The stderr notice says so.
