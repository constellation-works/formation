---
title: Formation — Seat card from the room — Design
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Accepted
feature: seat-card
doc_role: design
type: design
summary: Which card lines the room stores and which it reads live, roster version 3 and the card record in one schema step, `card set` and `card show`, who may write a card, and how a session on each provider gets its card from one typed line.
tags: [seat-card]
paths: ["crates/formation-core/src/app/card/**", "crates/formation/src/command/card/**", "crates/formation-store/src/driver/sqlite/schema/card.rs", "crates/formation-store/src/contract/roster.rs", "crates/formation-store/src/repository/roster.rs", "crates/formation-core/src/app/roster/**", "plugin/skills/formation/assets/seat-card.md"]
related_features: [role-reference, roster, delegated-authority, rule-catalog, seat-home, seat-folder, admiral-seat, shift-messaging]
related_artifacts: []
---

# Formation — Seat card from the room — Design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

The operator approved this design on 2026-12-10. It describes the mechanism as it will be built, and nothing here exists yet. It covers the card's lines, the roster fields a card reads, the record, two commands, write authority and how a session obtains its card. It leaves the grant and rule lists and mail delivery as they are.

The roster change in [§2](#2-the-roster-and-the-record) comes from the other draft written for this design, formation pull request 445. This draft first left five card values to be typed by hand, because the room held none of them. The other draft put them in the roster, and that part is folded in here.

## 1. What a card is made of

The printed card keeps the structure of [the seat card](../../../plugin/skills/formation/assets/seat-card.md). Each line has one source.

```markdown
You are `0-advisor-2`, advisor of `constellation` in formation `g-15`.
Read the Formation skill, then `references/role-advisor.md`, and follow its First turn.

skill:        /abs/path/to/skills/formation
house rules:  /abs/path/to/house.md
title:        0-advisor-2: designs and advice
group / room: g-15
record:       <task id>
crew:         `astra`
model:        <model>, high
workspace:    constellation
repo:         <owner/name>, base agent-main, selector <hm_owner/ws_name>
reports to:   0-chief
may message:  0-chief
settles:      nothing
rules:        `formation rule list --seat 0-advisor-2` (0 rules)
handoff:      <two or three lines from the last group's summary>
open items:   none waiting on you at start
order:        stand by for the chief's asks
```

| Line | Source | Read from |
| --- | --- | --- |
| The two opening sentences | Room | The seat's name, role and assigned workspaces on the applied roster, and the room's name. The role names the role file. The workspaces are the roster's `workspace` first, then the seat's `workspaces` list in order, duplicates dropped, comma separated |
| `group / room` | Room | The room's name |
| `skill`, `house rules` | Room | The roster's `skill` and `house_rules`, one pair for the room |
| `record` | Room | The roster's `record` |
| `crew` | Room | The seat's `crew` on the roster |
| `model` | Room | The roster's `model` and `effort` |
| `workspace` | Room | The seat's assigned workspaces: the roster's `workspace` first, then the seat's `workspaces` list in order, duplicates dropped, comma separated. Left out when the seat has none |
| `repo` | Room | The roster's `workspaces` entry for the seat's primary `workspace` only: repository, base branch and selector |
| `reports to` | Room | The roster's `reports_to`; `admiral` when it is empty |
| `may message` | Room | The roster's `routes` from this seat, as seat names in name order |
| `commands` | Room | A chief's card only: the `workspace` of every roster seat whose `reports_to` chain reaches this chief, each once, in name order, comma separated. Printed after `may message`. A chief with none staffed beneath it has no line, and no other role's card has one. Nothing is filed |
| `settles` | Room | The seat's effective list, as `formation grant list --seat <seat>` resolves it: one clause per entry with class, workspace and limit, or `nothing` |
| `rules` | Room | The list command and the count of rules `formation rule list --seat <seat>` returns |
| `procedures` | Room | Readiness, startup and close counts and any incomplete handoff when a procedure catalog applies |
| `title`, `unit`, `repair mode`, `attention`, `handoff`, `open items` | Filed | The seat's card record |
| Any other label (`order`, `task`, `done`, `subject`, `sources`, `specialists`, `roster`, `background`) | Filed | The seat's card record, printed after the lines above in the order first filed |

- **A room line is never stored.** It is read when the card is printed, so a grant entered an hour after the card was filed is on the next print.
- **A line with no value is left out,** as the template says today: a room line whose roster field is empty, or a filed line nobody filed.
- **Two template lines split.** `record: <task id>, crew <crew>` becomes `record` and `crew`. `workspace: <selector>, repo <name>, base <branch>` becomes `workspace` and `repo`. Each is then left out on its own when the roster lacks its value. All four are room lines once the roster carries the values ([§2](#2-the-roster-and-the-record)).
- **`model` is new on the card.** Role files already tell a seat what to do "when you run on a model other than the card says", and the card never said one.

### What the room did not hold

The request listed these among the values to read live. A room at schema version 26, read on 2026-12-10, held none of them:

| Value | What the room had | Now |
| --- | --- | --- |
| Crew | Nothing. A crew is a field of the tracker's task, and Formation does not read the tracker | `crew` on a roster seat |
| Repository, base branch, host-qualified selector | The roster's `workspace`, a short name | The roster's `workspaces` map |
| `may message` | Nothing. `roster apply` validated a roster's `routes` and stored none (`RosterSeats::replace`, `crates/formation-store/src/repository/roster.rs`) | The routes are stored on apply |
| `skill` and `house rules` paths | Nothing. `house load` reads the catalog from stdin and records no path | `skill` and `house_rules` on the roster |
| The session id in brackets after `reports to` and `may message` | The provider's own session id for each bound seat | Still not printed. See below |

**The card names seats, not session ids.** Seat mail addresses a seat by name. A native message on a desktop app needs that app's id for the session. In a live room on 2026-12-10, the id stored for the chief's seat was not the id the Claude desktop app addresses that session by, so printing the stored id would hand a seat an address that does not work. The same comparison was not made on Codex or Antigravity.

## 2. The roster and the record

One step is appended to the schema registry as version 27 (STD-03@3 §R23). It adds columns and tables and rewrites nothing, so a room made by an earlier build gains them, empty, the next time a writing command opens it.

```sql
ALTER TABLE roster_seat ADD COLUMN crew TEXT;
ALTER TABLE roster_application ADD COLUMN version INTEGER;
ALTER TABLE roster_application ADD COLUMN skill TEXT;
ALTER TABLE roster_application ADD COLUMN house_rules TEXT;
CREATE TABLE roster_route(
    from_seat TEXT NOT NULL,
    to_seat TEXT NOT NULL,
    PRIMARY KEY(from_seat, to_seat)
) STRICT;
CREATE TABLE roster_workspace(
    name TEXT PRIMARY KEY,
    selector TEXT,
    repo TEXT,
    base TEXT
) STRICT;
CREATE TABLE seat_card(
    seat TEXT PRIMARY KEY,
    filed_at INTEGER NOT NULL,
    filed_by TEXT NOT NULL
) STRICT;
CREATE TABLE seat_card_line(
    seat TEXT NOT NULL REFERENCES seat_card(seat) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    label TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY(seat, label)
) STRICT;
```

### Roster version 3

Formation has released version 2 of the roster format, and the format refuses unknown fields. New fields therefore make version 3. Versions 1 and 2 are read as they are today (STD-03@3 §R24).

```json
{
  "version": 3,
  "skill": "/abs/path/to/skills/formation",
  "house_rules": "/abs/path/to/house.md",
  "workspaces": {
    "orbit": {"selector": "<hm_owner/ws_name>", "repo": "<owner/name>", "base": "agent-main"}
  },
  "seats": [
    {"name": "orbit-0-capt", "role": "captain", "host": "claude-desktop", "workspace": "orbit",
     "model": "<model>", "effort": "high", "record": "<task id>", "crew": "<crew>", "reports_to": "0-chief"}
  ],
  "routes": [{"from": "orbit-0-capt", "to": "0-chief"}]
}
```

| Field | Rule |
| --- | --- |
| `skill`, `house_rules` | Optional, one pair for the room. An absolute path on one line |
| `workspaces` | Optional. Each key is a workspace name as a seat's `workspace` spells it. `selector`, `repo` and `base` are each optional. A seat's workspace needs no entry |
| `crew` on a seat | Optional, one line |
| `routes` | As today. Stored on apply, for version 2 and version 3 alike |

- **`roster check`** accepts versions 1, 2 and 3. **`roster apply`** accepts 2 and 3; version 1 stays check-only.
- **A version 2 file that carries a version 3 field** is refused as an unknown field, as it is today.
- **One apply replaces all of it.** The seats, routes, workspaces and the two paths are replaced together in the transaction that replaces the seats today. The two paths sit on the roster's one application row, since they arrive and leave with the roster.
- **The application row records the version.** `roster apply` stores the version of the file it applied, with the time and the seat. A row with no version was written by an earlier build, which accepted only version 2 (`roster apply` refused any other version), so it reads as version 2. The card reads this stored version and nothing else: a version 3 roster that sets none of its optional version 3 fields is still version 3.
- **Stored routes authorize nothing.** They are what a card prints under `may message`. `mail send` does not read them, and a roster still grants no routes.
- **`roster show` is unchanged.** `card show` is the reader of the new fields.

**What a card shows, by the roster version the room stores.**

| The room's roster | `skill`, `house rules`, `crew`, `repo` | `may message` |
| --- | --- | --- |
| Version 3 | Printed where the roster gives a value | Printed |
| Version 2, applied by a build with this step | Left out. `workspace` prints the short name | Printed |
| Version 2, applied by an earlier build | Left out | Left out, until the roster is applied again |

`card show` adds one stderr line when the stored roster version is 2, or is absent because an earlier build applied the roster, naming the lines it cannot print. For an absent version the line also names `may message`, whose routes an earlier build did not store. A stored version 3 prints no such line, whatever fields the roster sets. Those labels are reserved ([§3](#card-set)), so nobody files them by hand. The remedy is a version 3 roster.

### The card record

- **One row per filed line.** A card is small and always printed whole, and a row per line needs no second format inside a column to version later.
- **`position`** is the order in which a label was first filed for the seat. It orders the labels the template does not name.
- **`filed_at` and `filed_by`** record the last write: the time and the calling seat, or `admiral` for a terminal call.
- **The card is keyed by seat name and is not tied to the roster's rows.** `roster apply` replaces the roster and leaves cards alone. A card whose seat a later roster drops stays stored and cannot be printed until the seat is back.
- **A build that lacks the step** treats the room as it treats any newer room today (STD-03@3 §R10). This design adds no rule there.
- **A read on a room below version 27** finds no card tables and none of the new roster columns. It reports that nothing is filed, prints the room lines version 26 can supply, and runs no migration (STD-01@6 §R31).
- **Each write adds one audit event** naming the caller, the seat and the labels set and removed. The text is on the card; the text a write replaced is not kept.

## 3. Commands

One noun with two verbs (STD-01@6 §R1). `card` is the resource; `set` writes a seat's filed lines and `show` returns one card by its seat (§R2).

```sh
formation card set <seat> [ROOM | --room <room>] [--json] < lines
formation card show <seat> [ROOM | --room <room>] [--json]
```

### `card set`

Reads lines from stdin in the card's own form, at most 64 KiB:

```sh
formation card set 0-advisor-2 --room g-15 <<'EOF'
title: 0-advisor-2: designs and advice
handoff: none; this seat is new today
order: stand by for the chief's asks
EOF
```

- **A line is `<label>: <text>`.** A label is lowercase letters and single spaces, at most 24 characters. The text is the rest of the line. A value is one line, as on the card today. Blank lines are skipped.
- **It changes only the lines it is given** (STD-01@6 §R29). A label with text sets that line. A label with nothing after the colon removes it. Every other filed line stays as it was. Filing a whole card and changing one line are the same command.
- **Legacy procedures:** A `procedures` line filed before that label became room-owned is displayed as `procedures (legacy filed)` with its original text. Copy it to another filed label if needed and remove it with `procedures:`. Nonempty `procedures` input is still refused.
- **The whole input is applied or none of it.** One transaction under the room's write lock.
- **Output** names what it wrote (§R30). Terminal: `g-15 0-advisor-2: set title, handoff, order; 3 lines filed`. `--json`:

```json
{"room":"g-15","seat":"0-advisor-2","set":["title","handoff","order"],"removed":[],"unchanged":[],"lines":3,"filed_at":"2026-12-10T03:36:00+00:00","filed_by":"0-chief","notified":false}
```

- **A write that changes nothing** exits 0, lists every label under `unchanged`, keeps `filed_at` and `filed_by`, and sends no notice.

| Refusal `code` | When |
| --- | --- |
| `no_roster` | The room has no applied roster |
| `seat_not_on_roster` | The roster does not name the seat. The message lists the seats it does name |
| `card_writer_not_on_line` | The caller is not above the seat on the reporting line ([§4](#4-who-may-write-a-card)) |
| `card_line_malformed` | A line has no label and colon, or the label breaks the grammar. Names the input line number |
| `card_label_reserved` | The label is a room line's: `skill`, `house rules`, `group / room`, `record`, `crew`, `model`, `workspace`, `repo`, `reports to`, `may message`, `commands`, `settles`, `rules`, `procedures`, or `home`, which the archived [seat-home design](../_archived/seat-home/2_design.md) proposed; that design won't build, and `home` stays reserved. Empty `procedures` is allowed solely to remove a legacy filed line. Names the label and says the value comes from the roster or the lists |
| `card_label_repeated` | One input names a label twice |
| `card_too_large` | The seat's filed text would pass 8 KiB. Names the size reached |
| `room_closed` | The room is closed, as for `roster apply` |

Errors go to stderr as one line, or one JSON object with `error` and `code` in JSON mode, and exit 1; a bad flag exits 2 (§R19, §R20).

The 8 KiB bound keeps a card a bounded read (STD-08@4 §R1). The largest card filled by hand on 2026-12-10 was under 3 KiB.

### `card show`

Prints the complete card for one seat. It changes nothing and takes no lock that writes (§R31).

- **It needs no joined seat.** It is the first command a new session runs, before `mail join`. The seat is the argument and the room is `--room`, the session's joined room, or for a terminal call the one active room.
- **Terminal and piped output are the card's text,** exactly the block in [§1](#1-what-a-card-is-made-of) and nothing else on stdout (§R12).
- **`--json`** is one object, and the text is derived from it (§R6):

```json
{"room":"g-15","seat":"0-advisor-2","role":"advisor","filed_at":"2026-12-10T03:36:00+00:00","filed_by":"0-chief","lines":[{"label":"skill","source":"room","text":"/abs/path/to/skills/formation"},{"label":"title","source":"filed","text":"0-advisor-2: designs and advice"}],"text":"You are `0-advisor-2`, …"}
```

- **A seat on the roster with no filed lines** prints its room lines, with `filed_at` and `filed_by` `null` and one stderr line saying no lines are filed for it. A seat opened directly by the admiral still learns its record, parent and settles list this way.
- **Refusals:** `no_roster`, `seat_not_on_roster` and `room_required`, as above and as `roster show` refuses today.

Both commands get help with examples and golden fixtures for help and JSON (§R22, §R24), and a section in [the usage page](../../usage.md).

## 4. Who may write a card

A seat may set the card of any seat below it on the roster's reporting line: a seat whose `reports_to` chain reaches the caller. The admiral, calling from a terminal, may set any card.

- **The chief is above every seat,** so it files the cards of the aide, the captains, the advisors and the specialists, as it fills them today.
- **A captain files the cards of its own unit,** as it fills them today, and cannot touch another unit's.
- **No seat sets its own card.** A seat's order comes from above it.
- **The chief's own card** can be set only from a terminal, since no seat is above it.
- **This is a signal, not a lock,** in the sense the [admiral seat](../admiral-seat/2_design.md#a-signal-not-a-lock) design gives the phrase. Formation cannot prove a caller: every session runs as the operator's user, and `--as` names any seat. The rule stops the mistake of one captain rewriting another's unit, and the audit event shows every write with its caller.
- **A card grants nothing.** What a seat settles is the `settles` line, which is read from the grants and cannot be filed. The reserved labels exist so a filed line cannot claim a record, a parent or an authority the room does not hold.

## 5. How a session gets its card

A new session is given one line as its first message:

```
formation seat 0-advisor-2 g-15
```

The skill's entry step, which today reads "if you received a filled seat card", gains one case: when the first message is `formation seat <seat> <room>`, run `formation card show <seat> --room <room>`, and take its output as your seat card. From there the session follows its role file's First turn as now: retitle, join mail, claim the record.

- **Who sends the line.** The admiral types it into a session he starts himself. The chief and the captains send the same line as the first message of a session they start, in place of the filled card. A seat started either way reads the same card.
- **What the chief tells the admiral** for a seat he starts by hand is that one line. The pasted block goes away.
- **It does not collide with the order that opens a shift.** `formation solo orbit` names a unit; `seat` is not a unit name.
- **No hook delivers the card** ([decision](4_decisions.md#a-session-fetches-its-card)). The mail hooks act for a session that has joined a seat, and a new session has joined none. The first thing that could tell a hook which seat to look up is the typed line, and a session that can read that line can run the command.

| Host | What the route needs | State on 2026-12-10 |
| --- | --- | --- |
| Claude Desktop Code | The skill loaded, a shell, the binary on `PATH` | Seats on this host run `formation mail join` in their first turn every shift. The seat line itself is untried |
| Codex | The same | A Codex seat bound itself with `mail join` on 2026-12-10. The seat line is untried |
| Antigravity | The same | An Antigravity seat bound itself with `mail join` on 2026-12-10. The seat line is untried, and that Antigravity loads the skill from a directory `formation init` wrote is unverified ([setup](../setup/2_design.md)) |

A session with no skill loaded can be given the command itself: "Run `formation card show <seat> --room <room>` and take that seat." The card's `skill` line then gives it the path to read.

## 6. A card that changes under a running seat

- **A seat prints its card again instead of keeping a copy.** The First turn of every role file stops saving the card to `<seat_dir>/card.md`. After a compaction or a refresh the seat runs `formation card show <seat>` and reads its role file. The printed card is current; a saved copy was right only on the first turn.
- **A change is announced once.** When `card set` changes a line for a seat that a session has joined, it stores one envelope to that seat from the caller: the labels that changed and the command to print the card. It is a notice to print again, as grant-change and rule-change mail are notices to list again. `notified` in the output says whether one was stored. A seat no session has joined gets no notice; it reads the card when it starts.
- **Room lines announce nothing here.** A grant or rule change already mails the seats it affects.

## 7. What changes elsewhere

Designs that define a card line:

| Design | Change |
| --- | --- |
| [role-reference](../role-reference/2_design.md) §Seat card | The card is printed by `card show`, not pasted. "The card is kept" as `card.md` is replaced by printing it again. The template gains `model`, `crew` and `repo` and marks each line's source |
| [delegated-authority](../delegated-authority/2_design.md) | The `settles` line is printed from the effective list at each print; nobody copies `grant list --seat` onto a card |
| [rule-catalog](../rule-catalog/2_design.md) §5 | The `rules` line's count is read at each print. Its reason for not printing the rules themselves, the size of a seat's list, stands |
| [roster](../roster/2_design.md) §What the room holds | Version 3 of the format: the two paths, the `workspaces` map and a seat's `crew`. Routes are stored on apply |
| [seat-home](../_archived/seat-home/2_design.md) | Its `home:` line would have become a room line when that design was built. That design is archived and won't build; `home` is reserved now |
| [0-formation](../0-formation/1_overview.md) | The feature map gains this folder |

Skill and repository files:

| File | Change |
| --- | --- |
| `plugin/skills/formation/assets/seat-card.md` | Describes the printed card: each line, its source, and the `card set` input for the filed lines. No longer "fill and paste" |
| `plugin/skills/formation/SKILL.md` | The entry step takes the seat line; the step that fills a card files it |
| `references/start.md` | Step 8 stops copying `settles` and `rules`. Step 5 writes a version 3 roster with the two paths, the workspaces, each seat's crew and the routes. Step 9 files each card with `card set` and starts each seat with the seat line. Step 4 stops naming `seat_dir` as where the card is saved |
| `references/roster.md` | Version 3 and its fields; routes are stored |
| `references/role-chief.md`, `references/role-captain.md` | "Fill a seat card" becomes "file the card and send the seat line". A line rewritten on every card, such as `attention` at a handback, is one `card set` per seat |
| Every `references/role-*.md` First turn and resume step | Stops saving and re-reading `card.md`; prints the card |
| `references/provider-claude.md`, `provider-codex.md`, `provider-antigravity.md` | A started session's first message is the seat line |
| `references/continuity.md`, `references/run.md`, `assets/units.yaml`, `evals/cases.md` | Each names the card; read each and change what describes filling or saving it |
| `docs/usage.md` | The two commands, and "take a seat" in the table of what to say to a new chat |
| `AGENTS.md` | A "Seat card" row in the contract footprints table, with the roster contract and repository beside the card code |

## 8. Passed over

| Alternative | Why not |
| --- | --- |
| Store the whole rendered card at filing | It stores the record, model, parent, settles and rule count a second time, and the copy is stale at the next roster apply or grant. That is the fault being removed |
| Leave crew, repository and base, `may message` and the two paths as lines typed per seat, as this draft first had it | Two of them are the same path on every card, and the build's own criterion asks for recipients read from the room. The other draft's roster change replaced it |
| Replace the whole card on each write, with a closed set of columns, as the other draft had it | A one-line change, such as `attention` at a handback, would resupply every field, and a new card line would be a schema step |
| A separate one-row table for the two paths | The roster's application row is already one row that each apply replaces |
| Print the stored session id after `reports to` and `may message` | On Claude Desktop it is not the id a native message needs ([§1](#what-the-room-did-not-hold)) |
| A prompt hook that sees the seat line and injects the card | A second route to the same card, on a hook path that has not run in a live Antigravity conversation. See the [decision](4_decisions.md#a-session-fetches-its-card) |
| `mail join` returns the card | It would save a command. Join is a write, and reading a card must not need one; a session that only wants to read its card again would rebind |
| JSON on stdin, as `roster apply` and `house load` take | The card is prose a seat reads, and nothing queries a field of it. See the [decision](4_decisions.md#card-input-is-the-cards-own-text) |
| `card list` and `card remove` | No use seen. The chief knows what it filed, `card show` says when nothing is filed, and a card whose seat left the roster cannot be printed |
| Only the chief writes cards | Captains fill their own unit's cards today |
| Any joined seat writes any card | A seat could rewrite its own order or another unit's |

## 9. Build and verification

1. **The roster, the record and the two commands.** The schema step, roster version 3 with stored routes, `card set` with its notice and audit event, `card show`, help, goldens and the usage page.
2. **The skill.** The asset, the entry step, startup, the roster reference, the role and provider files, and the designs in [§7](#7-what-changes-elsewhere).
3. **One hand-started seat per host.** The trial below. Its result is recorded here, and the table in [§5](#5-how-a-session-gets-its-card) is corrected to say what was seen.

| Result | Check |
| --- | --- |
| Filed lines are stored and printed | After `card set`, `card show` prints each filed line once, in template order, and `--json` carries the same lines with `source: filed` |
| Room lines are live | Change the seat's model and crew and one route in the roster and apply it, enter a grant for the seat, then `card show`: `model`, `crew`, `may message` and `settles` show the new values with no `card set` between |
| Older rosters still apply | A version 2 roster applies, its routes are stored and the card prints `may message` and leaves out `skill`, `house rules`, `crew` and `repo`, with the stderr line. A room whose roster an earlier build applied (no stored version) prints the stderr line and also leaves out `may message`. A version 3 roster that sets none of its optional fields stores version 3 and prints no stderr line. A version 2 file with a `crew` field is refused. A version 1 file checks and does not apply |
| A partial write leaves the rest | Set five lines, then set one and remove one; the other three are unchanged and `unchanged` is empty |
| A refused write changes nothing | Input with one reserved label among valid lines exits 1 with `card_label_reserved` and the card is as before |
| The reporting line is enforced | A captain sets its sergeant's card and is refused on another unit's seat with `card_writer_not_on_line`; a terminal call sets any |
| Reading needs no seat and writes nothing | `card show` from a session that joined nothing prints the card; the room file is unchanged afterwards, and a version 26 room reports nothing filed |
| A change reaches a running seat | `card set` on a joined seat stores one envelope naming the labels; on an unjoined seat it stores none |
| The seat line works on each host | Start one seat by hand on Claude, Codex and Antigravity with only the seat line. Pass: the session prints its card, retitles, joins mail and claims its record with no further input |

## 10. Concerns & Honest Limitations

- **The route rests on the session following the skill.** Nothing in Formation makes a session run `card show` when it reads the seat line. This is the trust the pasted card has today, with one more step in it.
- **The seat line is untried on all three hosts.** What is seen is that sessions on each host run the binary. Whether each host's session acts on a card that arrives as a command's output the way it acts on a pasted one is not known. A host may treat it as data and ask the person first.
- **A fetched card is the chief's text.** A card the admiral pasted was his own message. The seat line he types assigns the seat; the order on the card is written by the seat above. For an act a host confirms with its user, the card is not that confirmation.
- **The roster is typed by hand.** The crew, the workspace map, the routes and the two paths are now typed once for the room in place of once per seat. A wrong value is on every card that reads it until the roster is applied again.
- **A printed route is not an enforced one.** `may message` shows what the roster says. Mail does not check it.
- **The write rule is a signal.** A session passing `--as` gets past it. The audit event is what shows it.
- **A replaced line's text is gone.** The audit names the label, the caller and the time, not the words that were there.
- **A notice can be missed.** It is seat mail, delivered as seat mail is on each host; an idle Antigravity conversation reads it at its next turn.
- **Values are one line.** A handoff of three sentences is one long line, as it is on a pasted card.
- **Not checked:** whether the id stored for a seat on Codex or Antigravity is the one that host's native message needs; how the shared SQLite kit treats a room at a version the running build lacks; every use of the card in the four skill files listed last in [§7](#7-what-changes-elsewhere); and the cards of sergeants and sentries, which this design assumes are filled the same way as the cards read on 2026-12-10.

## Task References

No public issue or pull request is cited.
