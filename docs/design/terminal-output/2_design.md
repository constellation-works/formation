---
title: Formation — Terminal output design
owner: claude
created_date: 2026-11-28
updated_date: 2026-12-30
status: Accepted
feature: terminal-output
doc_role: design
summary: The house rules for every human view and the proposed output of each read command, with one table writer and one width and colour resolver.
---

# Formation — Terminal output design

Today the roster table lists seats. The unbuilt [standing-groups design](../standing-groups/2_design.md) would add `roster show --texts`, with one line for each duty or rule that applies to the selected seat.

This document says how every read command will print for a person. The operator approved it on 2026-11-28. Each "Now" block is what the command printed before the build, and each "Proposed" block is the design. The reasons are in the [overview](1_overview.md).

**Built** (all four steps of the [overview's build](1_overview.md#6-build)): sections 2 through 9, for mail, status, roster, watch, grant and request views, with the empty and optional columns of rules 1 and 5. Two parts print differently: the `mail log --threads --full` bodies print after the table rather than under its rows (the kit's table cannot hold a body under a row; `mail log --full` has no table and prints each envelope as the header line of section 3 with its wrapped body), and the tables are not coloured yet. The roster and watch views use the same human table through a pipe, with every column, nothing cut and short times. Request list retains its tab-separated piped form.

Out of scope: JSON output, the piped default of a command, what a command reads or who may read it, hook delivery text, and the one-line confirmations of the writing commands.

## 1. House rules

These hold for every human view. Each exists because of a row in the [overview's table](1_overview.md#1-motivation).

1. **A table fits the terminal.** Each column is declared fixed, number or prose. Fixed and number columns keep their natural width, with one [exception for an oversized leading fixed cell](4_decisions.md#oversized-leading-fixed-cell). Prose columns share what is left and are cut at the tail with one `…`. When prose would be cut below 20 columns, optional columns are left out in the order the command states, whatever their position, and stderr names them ([optional columns](#optional-columns)). A table never runs past the terminal.
2. **No width, no cut.** The width comes from `COLUMNS`, then from the terminal. When neither gives one, nothing is cut. Piped and JSON output are never cut.
3. **One short time.** `HH:MM` for today, `MM-DD HH:MM` for earlier this year, `YYYY-MM-DD` before that, all UTC. This is the form `status` uses now. The full stamp stays in JSON.
4. **Numbers are right-aligned and an absent value is `-`,** in every table.
5. **A column that is empty in every row is left out** on a terminal. The piped form keeps every column, so `cut -f` positions do not move.
6. **A message reads `from → to` and carries its receipt as `#n`,** as on the status screen. A watch's mail shows the watch as its sender: `watch <name>`.
7. **Text a person reads in full is wrapped at word boundaries** to the terminal's width, with its indent kept on every line.
8. **Colour follows `status`:** dim header and times, one stable colour per seat, and a state's role from one table. It is decided in the shared resolver and carries no meaning of its own.

### Optional columns

Each list states which columns it can lose and in what order. No table is reordered to control what it loses: the order below is declared to the kit, and each table keeps the column order of its section.

| List | Left out, first to last | Still shown by |
| --- | --- | --- |
| `mail log` | `RE`, `STATE` | `mail show` |
| `mail log --threads` | `STATE` | `mail show` |
| `mail sent` | `ID` | `mail show`, JSON |
| `roster show` | `RECORD`, `EFFORT`, `MODEL`, `WORKSPACE` | JSON |
| `roster list` | `CLOSED BY`, `WORKSPACES` | JSON |
| `watch list` | `ADDED BY`, `SENT`, `EVERY (s)` | JSON |
| `grant list` | `FLAGS`, `FROM` | JSON |
| `grant list --by …` (authority view) | `FLAGS`, `ORIGIN`, `RANK` | JSON |
| `request list` | `OPTIONS`, `RECOMMEND`, `GRANT`, `LIMIT`, then, when the line still cannot fit, `CHOICE`, `SETTLED BY`, `ASK`, `CLASS`, `CHIEF` (when present), `HOLDER`, `STATE` | `request show` |

- **When they go.** The kit leaves them out while a prose column would be cut below 20 columns, or while the table is still wider than the terminal. A list with no prose column loses them only in the second case.
- **After them,** the kit leaves out further columns from the right and keeps the first, so no line is ever wider than the terminal. Stderr names every column left out to fit. A column that rule 5 leaves out is not named.
- **With no width** every column prints.

## 2. `mail log`

Now, at 190 columns, one envelope:

```
TIME                  FROM       TO         STATE      RECEIPT  RE  ID                    FIRST LINE
2026-11-29T02:51:43Z  0-colonel  0-maj-ops  delivered  76       -   colonel-wake-0249-gaps  0-colonel wake 02:49Z (<task>). Four task-filing gaps in ws_orbit merges since 00:49Z. Same terms as rece
ipt 73: if you think one deserves a rule, send me its wording and I'll put it to the operator; don't land it. (1) Red base: briefs requiring 'goldens or budgets unchanged' say nothing for when
 base CI is already red on one. The implementer trimmed out-of-scope descriptions and a golden, then reported 'goldens unchanged'. Its edits should have stopped it, or been listed as deviation
```

Proposed, at 120 columns:

```
RECEIPT  TIME         FROM                       TO                STATE      RE  FIRST LINE
     76  02:51        0-colonel                  0-maj-ops         stored      -  0-colonel wake 02:49Z (<task>). Four task-f…
     75  02:42        watch formation-attention  formation-lt      delivered   -  formation-attention | held_ready | high |…
     74  02:25        0-colonel                  scribe-lt         acked       -  The operator, ~02:30Z in my chat: "I thin…
     68  11-28 23:37  0-maj-ops                  0-colonel         acked      67  Done: verified the merge with the spec an…
```

- **The receipt leads,** because it is what `mail show <receipt>` takes. `RE` is left out when no listed envelope is a reply (rule 5).
- **`ID` leaves the table.** It stays in JSON and in `mail show`. It was the widest fixed column and is the sender's retry key.
- **`FIRST LINE` is the one prose column** and takes the width that is left. `--full` still prints whole bodies, wrapped under the row (rule 7).
- **`--threads`** gets the same treatment, and gains a leading `RECEIPT` column holding the first envelope's receipt. Today a thread row has no value `mail show` accepts.

## 3. `mail inbox` and `mail show`

Now:

```
Receipt 72 from 0-colonel (id colonel-wake-0049-gaps)
Sent 2026-11-29T00:52:26Z, delivered 2026-11-29T03:30:53Z
  0-colonel wake 00:49Z (<task>). Three task-filing gaps seen in today's ws_orbit merges, for the advisor brief or on-call-proced
ure-authoring if you agree: (1) A wording task that changes what an agent is told shipped before the slice that builds the rout
```

Proposed:

```
#72  00:52  0-colonel → 0-maj-ops  delivered 03:30  id colonel-wake-0049-gaps
  0-colonel wake 00:49Z (<task>). Three task-filing gaps seen in today's ws_orbit merges, for the advisor brief or
  on-call-procedure-authoring if you agree: (1) A wording task that changes what an agent is told shipped before the
  slice that builds the route it describes.

#73  00:52  0-colonel → 0-maj-ops  delivered 03:30  id colonel-wake-0049-gaps-fix
  Correction to receipt 72: don't land these yourself.
```

- **One header line per envelope,** in the order of a log row: receipt, time, seats, state, then the id. A reply adds `re #67` before the id.
- **The body is wrapped** (rule 7). `mail show` prints its thread the same way, oldest first.

## 4. `mail who` and `mail sent`

Now:

```
SEAT              UNDELIVERED  UNACKNOWLEDGED  HELD  SEEN
0-maj-ops         0            3               yes   2026-11-29T03:31:31Z
0-maj-arc            1            1               no    2026-11-28T21:50:54Z
general           0            0               -     -
```

Proposed:

```
SEAT       STATE      SEEN         UNDELIVERED  UNACKNOWLEDGED
0-maj-ops  listening  03:31                  0               3
0-maj-arc  away       11-28 21:50            1               1
general    -          -                      0               0
```

`STATE` replaced `HELD` on 2026-12-24, because `yes` and `no` did not say whether a seat would read its mail. [Shift messaging](../shift-messaging/2_design.md#when-a-seat-will-read-its-mail) defines the three states.

`mail sent` becomes `RECEIPT  TIME  TO  STATE  ID`, the log's order. It keeps `ID`, because a sender reads this list to find the key of a send it may retry.

## 5. `roster show`

Now:

```
group show-group, active, roster applied 2026-11-28T15:26:02Z by colonel
general
└─ colonel  colonel  —  opus  high  record-id  held, 0 unread
   └─ worker  worker  —  —  —  —  not joined
not on the roster: extra (seen never, 1 unread)
```

Proposed:

```
group show-group, active, roster applied 15:26 by colonel
SEAT          RANK    WORKSPACE  MODEL  EFFORT  RECORD     PRESENCE    UNREAD
general       -       -          -      -       -          -                -
└─ colonel    colonel -              opus   high    record-id  held             0
   └─ worker  worker  -          -      -       -          not joined       -
not on the roster
extra         -       -          -      -       -          never seen       1
```

- **The tree stays in the first column** and the six fields get a header and aligned cells.
- **`PRESENCE` is one of** `held`, `seen <time>`, `never seen`, `not joined`.
- **A group with no roster** prints `SEAT  PRESENCE  UNREAD` for its joined seats. Today that view is a different, unaligned list.

## 6. `roster list`, `watch list`, `grant list`, `request list`

- **`roster list`:** short times in `OPENED`, `CLOSED` and `LAST SEEN`, and `SEATS` aligned as text under its header.
- **`watch list`:** short times in `LAST READ` and in the reader line (`reader formation-lt, pid 11065, last beat 03:31`). Nothing else changes: it is the one table that already follows the rules.
- **`grant list`:** `LIMIT` becomes a prose column. The other columns are unchanged.
- **`request list`:** `ASK`, `SETTLED BY` and `LIMIT` become prose columns. `OPTIONS`, `RECOMMEND`, `GRANT` and `LIMIT` are the optional columns, left out in that order when the terminal is narrow. `SETTLED BY` is cut before it is left out: a relayed answer reads `general, relayed by <seat> (self-entered)`, and at 100 and 120 columns that cut keeps the decider and `CHOICE` on the row. When the line still cannot fit, the kit then leaves out `CHOICE`, `SETTLED BY`, `ASK`, `CLASS`, `CHIEF` when present, `HOLDER` and `STATE` from the right, in that order. `request show` prints all of them.

`rule list` is not in this list. On a terminal it is a page of full sentences under their subjects ([rule catalog](../rule-catalog/4_decisions.md#rules-on-a-terminal-are-a-page-not-a-table)).

## 7. `request show`

Now `Request: <request>`, `State: settled`, `Asker: app-lt` and ten more lines, each a capitalized label with its value directly after. Proposed is the label column `status` uses:

```
request   <request>, settled
asker     app-lt
class     land (app)
record    reviewed-change
opened    11-28 21:12, updated 21:40
ask       Land the reviewed change?
            a  Land
            b  Wait
advice    asker recommends a
settled   a, by app-lt at 21:40 (grant catalog)
```

A blocking request says `blocking` on the first line. One that is not says nothing.

## 8. One writer, one resolver

- **Tables are the kit's.** Formation takes `cw-cli`, the shared kit crate its sibling command lines render with, and every table is a kit `Table` written through the kit's `Sink`. The five hand-written writers are removed. A prose column is the kit's truncatable column.
- **Width and colour are the kit's `Terminal`,** the one decision STD-01@4 §R17 asks for. `status` stops reading the terminal itself.
- **The output mode stays Formation's.** Mail keeps JSON as its piped form and `FORMATION_FORMAT` keeps its values, so Formation resolves the mode as it does today and passes the result to the kit as the requested format. The kit never reads `FORMATION_FORMAT` for a decision.
- **The short time and the body wrapping are one function each,** moved out of `status` into `output/common`.
- **A rule the kit lacks is added to the kit,** not written here. Leaving out a column that is empty in every row (rule 5) and leaving out optional columns in a stated order (rule 1) reached the views that way, in build step 4 ([decisions](4_decisions.md#tables-and-the-terminal-decision-come-from-the-shared-kit)).

## 9. `status`

One change. Its recent mail falls back to 120 columns when no width is known, which cuts piped output against STD-01@4 §R15. Under rule 2 the piped form prints each first line whole. The operator approved removing the cut ([decisions](4_decisions.md#piped-status-and-the-120-column-cut)).

## 10. Compatibility

- JSON is unchanged, and so is each command's piped default. A script that parses output is unaffected.
- The human tables change shape, and their goldens change with them.
- `FORMATION_FORMAT=human` through a pipe prints the human view with no cut, because a pipe has no width.

## 11. Verification

- **One line per row:** at pinned widths of 80, 120 and 200 columns, each list prints as many body lines as it has records, and no line is wider than the width.
- **No cut without a width:** with no width, each list prints every value whole.
- **Goldens:** each human view has a fixture at one pinned width. JSON fixtures do not change.
- **Colour:** with `NO_COLOR` set, or through a pipe, no view prints an escape.
- **Optional columns:** at 80 columns each list in the [optional columns](#optional-columns) table leaves out its columns in the stated order, and stderr names them.

## 12. Concerns & Honest Limitations

- **A very narrow terminal shows few columns.** Once every optional column is gone, the kit leaves out further columns from the right and keeps the first. If the first column alone exceeds the terminal width, the kit shortens it with an ellipsis under the [R37 exception](4_decisions.md#oversized-leading-fixed-cell).
- **The short time drops the seconds and, for today, the date.** Two envelopes sent in one minute show the same time. The receipt orders them, and JSON carries the full stamp.
- **Every human golden changes.** The three build steps each rewrite the fixtures of the commands they move.
- **The mocks are drawn by hand.** Column widths in this document are illustrative. The fixtures written in the build are the contract.
