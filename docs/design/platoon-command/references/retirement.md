---
title: Formation — Retiring the legacy rooms
type: reference
created_date: 2026-12-21
updated_date: 2026-12-21
summary: Every legacy command, flag, setting, hook route and design, marked remove, keep or replace, with what must be fixed before the old writers go.
tags: [platoon-command]
---

# Formation — Retiring the legacy rooms

Version 2 is the only way to run a shift. The commands that wrote legacy
rooms are gone, and so is `--cli-version`. Closed legacy groups stay readable.

This list was checked at `fa1117e` by running every command under both
contract versions, against copies of 21 real closed groups and a new version 2
group. The designs are archived and corrected, and the commands, arguments and settings below
are removed. The code that only `group import` and the interim group format use follows
in its own change.

- [What was decided](#what-was-decided)
- [How closed legacy groups stay readable](#how-closed-legacy-groups-stay-readable)
- [Fix before removing anything](#fix-before-removing-anything)
- [Commands](#commands)
- [Arguments and values](#arguments-and-values)
- [Settings and files](#settings-and-files)
- [Hooks](#hooks)
- [Designs](#designs)

## What was decided

The operator approved this list on 2026-12-21. That covers removing
`group import`, archiving seven designs, and removing the old commands without
a release that warns first. See
[Legacy commands are removed at once](../4_decisions.md#legacy-commands-are-removed-at-once-deviating-from-std-017-r35).

## How closed legacy groups stay readable

Keep one read-only reader for the old room databases. It opens all 21 closed
groups today, in the oldest format and the newest. `group list` and
`group show` find them by name, and the original files are never changed or
moved.

`group import` goes, because it does worse:

- It refused 16 of the 21 groups, because old seat files or folders are open to
  other users. Five imported.
- After an import, `mail log` returns an empty list for a group that holds 370
  messages. Requests, grants, rules and seats are refused with advice to apply a
  plan. The original room has all of them.
- No group has been imported in the operator's home, so removing the command
  loses nothing.

## Fix before removing anything

[#921](https://github.com/constellation-works/formation/pull/921) closed three gaps. On a
closed legacy group:

- `roster list` and `roster show <seat>` read it, with each seat's brief;
- every reader leaves its files unchanged, and `mail send`, `mail ack` and `mail join` are
  refused. This replaces the older rule that a closed room still accepts mail;
- a group that never had a roster gives empty lists of requests, grants and rules.

The removal closed the last one: error messages and help no longer name removed
commands, `--room`, the admiral or the chief, except when a legacy group is read.

## Commands

| Legacy command | Verdict | Use instead |
| --- | --- | --- |
| `card set` | Remove | `roster update <seat>` |
| `card show` | Remove | `roster show <seat>` |
| `roster check` | Remove | `group check` |
| `roster apply` | Remove | `group add` to open, `group apply` to change |
| `roster close` | Remove | `group close` |
| `roster list`, listing rooms | Replace | `group list`. `roster list` lists seats |
| `roster show`, showing a room | Replace | `group show`. `roster show <seat>` shows one seat |
| `mail join`, creating a room | Replace | `group add`, then `mail join`, which refuses an unknown group |
| `group import` | Remove | `group show` and the other readers |
| `watch add`, `check`, `list`, `pause`, `remove`, `resume`, `run`, `stop`, `wait` | Keep | They work in version 2 since #898 |

Keep these. They are part of version 2 already. The readers, grants and mail were
run in a version 2 group for this list. The unit, close and request writes were not.

- `init`, `update`, `completions`, `status`, `hook`
- `group add`, `apply`, `check`, `close`, `handoff`, `list`, `show`, `start`, `update`
- `roster add`, `list`, `retire`, `show`, `update`
- `unit add`, `list`, `move`, `retire`, `show`, `update`; `rank list`, `show`
- `duty check`, `list`, `show`, `report`, `verify`, `block`, `waive`, `handoff`
- `mail ack`, `inbox`, `join`, `log`, `send`, `sent`, `show`, `who`
- `grant add`, `check`, `list`, `revoke`, `withhold`; `house check`, `load`; `rule list`, `show`
- `request advise`, `carry`, `list`, `open`, `pass`, `reopen`, `settle`, `show`

Two of them also take a closed legacy group as a source, and should keep doing
so: `group add --from` and `request carry --from`. Both need the operator's
terminal for that. Neither changes the source.

## Arguments and values

| Legacy form | Verdict | Use instead |
| --- | --- | --- |
| `--cli-version`, with either value | Remove | Leave it out. There is one command line, and it does what version 2 does today |
| `--room`, on every command that takes it, visible or hidden | Replace | `--group` |
| A room name as the last argument, `[ROOM]` | Replace | `--group` |
| `request settle --admiral`, `request reopen --admiral` | Replace | `--general` |
| `request list --waiting admiral` | Replace | `--waiting general` in a current group. A room from before this release keeps `--waiting admiral`, which lists the requests waiting on the admiral there; `general` is refused |
| `request list --chief` | Remove | A group has one colonel, so it filters nothing |
| `roster list --status` | Replace | `group list --status`, or `roster list --active` |
| `--as admiral` | Remove | The operator's terminal needs no seat name |
| `chief`, `advisor`, `aide`, `sentry` and `specialist` as a rank to grant to | Remove | `colonel`, `major`, `captain`, `lieutenant`, `sergeant`. Version 2 refuses the old names already |

A removed command or flag fails as any unknown one does, with exit 2 and nothing
written. In a current group, a removed name used as a value, such as `--waiting admiral`, is
refused with exit 1 as a name the group does not know. A room from before this release is the
exception: it keeps its original names when read, so `--waiting admiral` answers there and
`--waiting general` is refused with exit 1. That is the room's own vocabulary, not an alias.
A removed form gets no error of its own, no alias and no hidden form. The "Use
instead" columns here are the source for the table in the changelog, which must cover
every removed form. Settings that would otherwise be ignored in silence are different:
see [Settings and files](#settings-and-files). Legacy groups keep their original rank names when read.

STD-01 §R35 asks for one release that warns before a removal. This removal skips
it, under a [recorded deviation](../4_decisions.md#legacy-commands-are-removed-at-once-deviating-from-std-017-r35).

## Settings and files

| Legacy setting or file | Verdict | Use instead |
| --- | --- | --- |
| `FORMATION_ROOM` | Replace | `FORMATION_GROUP`. Setting the old one is an error that names the new one |
| `FORMATION_GROUP`, `FORMATION_HOME`, `FORMATION_FORMAT` | Keep | |
| House file, `version` 1, 2 or 3 | Keep | None of the three is tied to rooms |
| House file, `holder = "admiral"` | Replace | `holder = "general"`. The operator's own file uses the old word, so accept it with a warning for one release |
| House file, a legacy rank in `to` | Remove | The version 2 ranks, or `all` |
| Roster file with `seats` (versions 1 to 3) | Remove | A plan file with `units` |
| `duty.toml` | Keep | |
| `rooms/<name>/` | Keep, read-only | Includes the old seat folders and cards |
| A room database holding an interim version 2 group | Remove its reader | No release wrote this format, and none of the 21 groups uses it |
| `sessions/` | Stop reading and writing | The files can stay. Session routes are in the database |
| `examples/roster.json` | Remove | `examples/plan.json` |

The skill's legacy role files, seat card, roster check and unit sizes go with
the skill rewrite. The list of files that `init` installs changes with them.

## Hooks

| Route | Verdict |
| --- | --- |
| `formation hook --provider --event --hold`, as installed for Claude, Codex and Antigravity | Keep. The installed commands name no version, so nobody has to reinstall |
| Delivery to a session bound in the database | Keep |
| Delivery to a session bound to a legacy room through `sessions/` | Remove. Every legacy group is closed, so it can deliver nothing |

## Designs

| Folder | Verdict | Why, and what moves to platoon-command first |
| --- | --- | --- |
| `0-formation` | Archive | Describes the old roles and line-ups. Move the problem, the app's limits, the message rules, the failure modes, the measures and the vision |
| `admiral-seat` | Archive | The general replaces the admiral. Move the rule that a terminal call is the operator's and no session can claim to be the operator |
| `formation-scale` | Archive | Companies replace divisions, and one colonel replaces peer chiefs. Move two rules: a rank never names a model, and how a design round is judged |
| `role-reference` | Archive | `duty.toml` and `rank show` replace the role files. Move the rules for one skill and a separate house file |
| `roster` | Archive | `group list`, `group show` and the seat commands replace it |
| `seat-card` | Archive | The brief is part of the roster entry |
| `seat-folder` | Archive | Version 2 seats have no folder |
| `delegated-authority` | Keep, correct | Grants and requests are current. The ranks and routing are not |
| `mail-log` | Keep, correct | Current apart from the names |
| `rule-catalog` | Keep, correct | Current apart from the names |
| `shift-messaging` | Keep, correct | Hook delivery and its trials are current |
| `terminal-output` | Keep, correct | Current apart from the names |
| `watch` | Keep, correct | Current, with the version 2 rules from #898 |
| `setup` | Keep | Already current |

Five entries in `canon.toml` point at decisions in `0-formation`. Those decisions
still hold, so their links follow the folder.
