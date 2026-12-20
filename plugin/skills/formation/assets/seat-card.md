# Seat card

## Version 2 brief

In an explicitly selected version 2 group, read the approved assignment from `formation --cli-version 2 roster show <seat> --group <group> --json` and its pinned phase instructions from `formation --cli-version 2 duty show <seat> --assigned --group <group> --json`. Read `status --group <group>` with the same CLI version for pickup and command load. Confirm the current session and generation from the group records. Keep the `[<group>] <seat>: <scope>` title prefix once. Carry the task ID, reporting parent, role, scoped authority and first action in the brief. Keep disposable files in workspace `tmp/` and cite saved evidence as `GROUP/ARTIFACT` after verification. See [platoon command](../references/platoon-command.md) for host and close procedures.

## Legacy room card

A seat prints its card from the room with `formation card show <seat> --room <room>` instead of receiving a pasted block. After the version 3 roster is applied, the parent (`0-chief` or `<ws>-0-capt`) files the seat's written lines with `formation card set <seat> --room <room>` and starts the session with the one-line seat message:

```text
formation seat <seat> <room>
```

Each line of the printed card has one source (`room` or `filed`). A room line whose roster field is empty, or a filed line nobody filed, is omitted. Every seat retitles its own visible chat to `title` on its first turn using its host's provider procedure, and prints the card again with `formation card show <seat>` after compaction, refresh or card-change mail instead of saving `card.md`. For a standing seat with no live shift, use the `no shift` forms on `attention`, and leave out any shift ID, deadline, checkpoint or handoff destination: never invent one.

## Printed card

```markdown
You are `<seat>`, <role> of `<ws[, ws...]>` in formation `<group>`.
Read the Formation skill, then `references/role-<role>.md`, and follow its First turn.

skill:        /abs/path/to/skills/formation
house rules:  /abs/path/to/house.md
title:        <seat>: <short role or scope>
unit:         <solo | duo | trio | squad | squad (repair mode off)> (<line-up>)
group / room: <group>
record:       <task id>
crew:         `<crew>`
model:        <model>, <effort>
workspace:    <ws[, ws...]>
repo:         <owner/name>, base <base_branch>, selector <hm_owner/ws_name>
reports to:   <parent seat | admiral>
may message:  <allowed seat names | none>
commands:     <a chief's workspaces, comma separated; chief cards only>
repair mode:  <on | off>
attention:    <yours (no resident or seat) | standing seat <workspace>, shift <mandate id> | standing seat <workspace>, <between shifts | paused | stopped>, no shift | unit temporary owner (seat <workspace> paused, shift <mandate id> cannot act) | unit temporary owner (seat <workspace> paused, no shift) | resident <mandate id>>
settles:      <briefing: classes, workspaces and limits from `formation grant list --seat <seat>` | nothing>
rules:        `formation rule list --seat <seat>` (<n> rules)
handoff:      <two or three lines from the last group's summary>
open items:   <attention counts by kind; what waits for the admiral>
```

Any extra filed labels (`order`, `task`, `done`, `subject`, `sources`, `specialists`, `roster`, `background`) print after the lines above in the order first filed.

## Line sources

| Line | Source | Read from |
| --- | --- | --- |
| Opening sentences | Room | Seat name, role and assigned workspaces on the applied roster, and the room's name. The workspaces are the roster's `workspace` first, then the seat's `workspaces` list in order, duplicates dropped, comma separated |
| `skill`, `house rules` | Room | Roster's `skill` and `house_rules` paths |
| `group / room` | Room | Room name |
| `record`, `crew`, `model`, `workspace` | Room | Seat's `record`, `crew`, `model` + `effort` on the roster; `workspace` is the seat's assigned workspaces: the roster's `workspace` first, then the seat's `workspaces` list in order, duplicates dropped, comma separated. Left out when the seat has none |
| `repo` | Room | Roster's `workspaces` entry (`repo`, `base`, `selector`) for the seat's primary `workspace` only |
| `reports to` | Room | Seat's `reports_to` (`admiral` when empty) |
| `may message` | Room | Roster's `routes` from this seat in name order (`none` when empty) |
| `commands` | Room | A chief's card only: the `workspace` of every roster seat whose `reports_to` chain reaches this chief, each once, in name order. Read from the roster and never filed. Omitted when none are staffed beneath it |
| `settles` | Room | Effective list from `formation grant list --seat <seat>` (`nothing` when empty) |
| `rules` | Room | `formation rule list --seat <seat>` and the live rule count |
| `title`, `unit`, `repair mode`, `attention`, `handoff`, `open items` | Filed | Seat's card record (`formation card set`) |
| Extra labels (`order`, `task`, `done`, `subject`, `sources`, `specialists`, `roster`, `background`) | Filed | Seat's card record (`formation card set`) |

## Filing lines with `card set`

A seat sets only cards below it on the roster's `reports_to` chain (no seat sets its own card; a terminal admiral call sets any). Room labels (`skill`, `house rules`, `group / room`, `record`, `crew`, `model`, `workspace`, `repo`, `reports to`, `may message`, `commands`, `settles`, `rules`, and `home`) are reserved and refused by `card set`.

```sh
formation card set <seat> --room <room> <<'EOF'
title: <seat>: <short role or scope>
unit: <unit> (<line-up>)
repair mode: <on | off>
attention: <attention ownership>
handoff: <two or three lines from the last group's summary>
open items: <attention counts by kind; what waits for the admiral>
order: <seat order>
EOF
```

- Format: `<label>: <text>`, one line per label (lowercase ASCII letters and single spaces, at most 24 characters; blank lines skipped; max 64 KiB stdin, 8 KiB filed text).
- Partial updates: only the supplied labels change; a label with nothing after `:` removes that line; omitted labels keep their stored values.
