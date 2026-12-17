---
title: Formation — Roster view design
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-17
status: Accepted
feature: roster
doc_role: design
summary: Roster listing and seat views, presence, the room close marker and compatibility.
---

# Formation — Roster view design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

## Shape

```sh
formation roster list [--status active|closed] [--json]
formation roster show [<room>] [--json]
formation roster close [--room <room>]
```

The argument is a room name, as in every other Formation command. A room is named after the day's group, and the help says so. The CLI keeps one noun.

### `roster list`

```
ROOM  STATUS  OPENED            CLOSED            SEATS     WORKSPACES                LAST SEEN
g-12  active  2026-11-27 15:26  —                 6/8 held  orbit, formation, scribe  now
g-11  closed  2026-11-27 06:59  2026-11-27 15:15  0/5       orbit                     15:11Z
g-10  active  2026-11-25 16:09  —                 0/4       orbit, scribe             2 days ago
```

- **Every room under the home, newest first.** `--status` keeps one status.
- **`SEATS` is held seats over planned seats.** A room with no applied roster shows its joined seats and `no roster`.
- **`LAST SEEN` is the latest presence of any seat.** It is what shows that a room nobody closed is old, as in the third row.
- **It reads and writes nothing.** It opens each room read-only and creates no file. A room it cannot read is named on stderr and the rest are still listed.

### `roster show`

```
room g-12, active, roster applied 15:26Z by 0-chief
admiral
├─ 0-chief            chief     —          opus high     <record>  held
│  ├─ orbit-0-capt    captain   orbit      opus high     <record>  held
│  │  ├─ orbit-1-sgt  sergeant  orbit      sonnet medium —         not joined
│  │  └─ orbit-1-sentry sentry  orbit      haiku medium  —         seen 20:32Z, 2 unread
│  └─ scribe-0-capt   captain   scribe     opus high     <record>  held
├─ 0-advisor          advisor   —          fable high    <record>  held
└─ 0-aide             aide      —          haiku high    —         seen 17:29Z
not on the roster: <seat> (joined 20:12Z)
```

- **Drawn by reporting line,** from each seat's `reports_to`. A seat with none hangs from the admiral.
- **The last column is live:** `held`, or when the seat was last seen and how much mail no hook has delivered to it. It is the same presence and the same count `mail who` reports.
- **Two mismatches are named.** A planned seat that has not joined reads `not joined`. A joined seat that no roster names is listed under the tree.
- **With no argument** it shows the room the calling session is joined to, and is refused with `room_required` outside one.
- **A closed room** shows the roster as it stood at close, with each seat's last presence.
- **A room with no applied roster** prints its joined seats in one flat list and says no roster is applied.

### What the room holds

| Added | Where | Why |
| --- | --- | --- |
| `model`, `effort` and `record` on a seat, all optional | The roster format, version 2 | They are in the chief's hand-written roster today and nowhere else |
| When the roster was applied and by which seat | The room, written by `roster apply` | The first line of `show` and the `OPENED` column |
| When the room was closed and by which seat | The room, written by `roster close` | The status |
| `skill`, `house_rules`, `workspaces` map (`selector`, `repo`, `base`) and seat `crew`, all optional | The roster format, version 3 | Supplies the room lines printed by `card show` ([seat-card](../seat-card/2_design.md#2-the-roster-and-the-record)) |
| `routes` stored on apply (for version 2 and version 3 alike) | The room, written by `roster apply` | Printed as `may message` on the card; grants no routes or authority |

Version 2 added the first three fields without a third version before release; `skill`, `house_rules`, `workspaces` and `crew` make version 3. `roster show` is unchanged.

### Status and close

A room is `active` until `formation roster close` records its end, and `closed` after. A refused close leaves it `active`.

- **Close is a marker, written only when every close check is satisfied.** It removes nothing and leaves the room readable. Mail in a closed room is unchanged.
- **A close with watches is refused.** `watches_active` requires stopping the reader and removing every watch, including paused watches, before close. Reader and standby leases alone do not prevent close. This check runs before opening closing duties.
- **A close with an unsatisfied check is refused.** Where the procedure catalog gives a roster seat a close check that is not satisfied, `roster close` opens the close checks of each joined seat, then returns `closing_duties_pending` with the unresolved items and writes no marker. The room stays `active`, its mail and watches are unchanged, and the opened checks stay open for the next attempt. Use `formation procedure report` or `formation procedure verify` to record evidence, or close incomplete with `--handoff-owner`, `--handoff-reason`, and one `--unresolved <item> --next-action <text>` pair for every listed item. The handoff is recorded with the incomplete close.
- **A closed room is read-only.** `roster apply`, card and procedure writes, `grant add`, `grant withhold` and `grant revoke`, `house load` (and its `grant load` alias), `watch add`, `pause`, `resume`, `remove`, `stop`, `run` and `wait` and the request writes `request open`, `advise`, `settle`, `pass` and `reopen` refuse with `room_closed` and store or mail nothing, so an ended formation's roster, authority, watches and requests are not rewritten. `show`, `list` and `check` commands still read. A request still open at close stays open in the closed room's record, and `request carry` moves a copy into the next room. Day grants end at close: `grant check` no longer takes a day grant from a closed room, while catalog and house defaults and withholds are unchanged.
- **Closing twice changes nothing** and reports the first close.
- **Rooms that exist today have no marker** and list as `active`. The chief or the admiral closes each old one once.

### Skill changes

| File | Change |
| --- | --- |
| [Roster checks](../../../plugin/skills/formation/references/roster.md) | Gains `list`, `show` and `close` |
| [Startup](../../../plugin/skills/formation/references/start.md) | The chief writes one roster file, applies it, and names the room on its record. It no longer writes the roster as a comment. A seat or unit added later is an edit to the file and a second apply |
| [Close-out](../../../plugin/skills/formation/references/close-out.md) | After `formation watch stop`, the opening chief removes every watch before closing the group and then running `formation roster close` |

### Compatibility

- `roster check` and `mail who` are unchanged. The first `roster apply` still bootstraps a room without requiring the opening chief. Replacing an applied roster requires the opening chief joined to the room — the recorded applier while it is still a chief on the roster, else the roster's sole chief — or the admiral on a terminal; with several chiefs and no still-eligible recorded applier there is no opening chief, so only the admiral can replace it. A closed room still refuses `roster apply` with `room_closed`, as it refuses every other write listed under Status and close.
- An older room file opens: the new values are added by append-only schema steps and are empty until an apply or a close writes them.
- A room addressed by a path outside the home works with `show` and `close` and is absent from `list`.

### Passed over

| Alternative | Why not |
| --- | --- |
| One `show` for the current room only | It cannot say which formations exist, or whether yesterday's was closed |
| Derive the status from presence | A formation whose seats are idle overnight would read as ended, and an ended one with a lingering session as running |
| Read the notes store's list of groups | That store is optional, and it knows members but no rank, parent or mail state |
| A pane beside the chat | The command serves the admiral and every seat now. A pane can read its JSON later |

## Decided

The operator, 2026-11-27, approved the scope as drafted. The approval reached him as a design request through the chief and was given in the chief's chat. Two points were open questions in the draft and were approved with the recommendation:

1. **No third status for an abandoned room.** Two statuses and the `LAST SEEN` column show it, and a threshold for "abandoned" would be a guess.
2. **A closed room does not refuse mail.** A seat finishing its handoff after the close still needs its inbox. A closed room is otherwise read-only: roster apply, card and procedure writes, grant add/withhold/revoke, house load, watch add, pause, resume, remove, stop, run and wait and the request writes (open, advise, settle, pass, reopen) refuse `room_closed`, and day grants end at close. The operator settled this on 2026-12-17 (request req-g-20-c59bcea33fb03c2b18c3c5159e8791e6, option a), replacing the earlier scope in which only `roster apply` was refused.

## Build

1. **`roster show`.** The three seat fields, the applied stamp, and the command with its two mismatches. It follows the task that adds `roster apply`.
2. **`roster close` and `roster list`.** The close marker, the refusal of a later apply, and the listing.
3. **The skill.** The roster reference, the startup step and the close-out step.

## Verification

| Result | Check |
| --- | --- |
| The roster is readable | After `roster apply`, `roster show` prints every seat under its parent with rank, workspace, model, effort and record; `--json` carries the same fields |
| Planned and joined are compared | A planned seat that has not joined reads `not joined`; a joined seat that no roster names is listed under the tree |
| Live state matches mail | For each seat, `held` and the unread count in `roster show` equal those in `mail who` at the same moment |
| A room with no roster still shows | `roster show` on a room with joined seats and no applied roster lists them and says no roster is applied |
| Formations are listed | With one closed and one open room in the home, `roster list` shows both, `--status closed` shows one, and the home's files are unchanged afterwards |
| The end is recorded | After `roster close`, the room lists as `closed` with the time, a second close changes nothing, and the room is read-only: `roster apply`, card and procedure writes, `grant add`, `grant withhold`, `grant revoke`, `house load`, `watch add`, `pause`, `resume`, `remove`, `stop`, `run` and `wait` and `request open`, `advise`, `settle`, `pass` and `reopen` are refused with `room_closed`, and day grants no longer authorize |
| The end waits for the checks | With a close check unsatisfied, `roster close` returns `closing_duties_pending` with the unresolved items, the joined seats' close checks are open, and the room lists as `active` with no closure stamp and its mail unchanged |
| The roster is written once | On the first formation day after the skill change, the chief's record names the room and carries no roster comment |

## Concerns & Honest Limitations

Not verified by a check: that a seat marked `held` is doing its job. Presence says a session renewed its seat within the last minute and a half, and nothing more.

## Task References
