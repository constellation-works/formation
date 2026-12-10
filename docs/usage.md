---
type: guide
summary: How the admiral runs a shift in practice — what to say to the chief, the few commands worth typing yourself, and what to do when something refuses.
reader: an operator acting as the admiral for a Formation shift
question: how do I run a shift in practice?
created_date: 2026-11-24
updated_date: 2026-12-10
---

# Using Formation

You run a shift by talking to the chief. The chief staffs captains, and the captains run the commands: mail, watches, requests, grants. This page covers what you say, the few commands worth typing yourself, and what to do when something refuses. For every flag, run `formation <command> --help`. The agents' side is in the [Formation skill](../plugin/skills/formation/SKILL.md).

## Contents

- [Running a shift](#running-a-shift)
- [Plugin package](#plugin-package)
- [Room status](#room-status)
- [Local inbox](#local-inbox)
- [Seat cards](#seat-cards)
- [Requests and authority](#requests-and-authority)
- [Watching](#watching)
- [Hooks](#hooks)
- [When something refuses](#when-something-refuses)
- [Reference](#reference)

## Running a shift

| You want | Say to a new chat, or to the chief |
| --- | --- |
| Open a shift | `formation solo formation`, or `formation squad orbit, solo scribe` (a unit and its workspace, comma-separated) |
| Take a seat | `formation seat <seat> <room>`, for example `formation seat 0-advisor-2 g-15` (the session prints its card from the room) |
| See how it's going | "status", or run `formation status` yourself |
| Add a workspace | `formation add duo canon` |
| Resize a unit | `formation trio scribe` |
| Watch CI or the Orbit board | "watch CI on agent-main". The captain adds the watch. |
| Hand out authority for the day | "you can land release PRs on Linux green". The chief records a grant. |
| End the shift | "formation-complete". Each captain clears its board and leaves a handoff. |

Your words in chat are what count. A message between seats is a request, never your approval. A captain that is refused something brings it to you through the chief.

## Plugin package

Install once per machine:

```sh
npm install -g @orbit-tools/formation   # or a release binary
formation init                           # skill and hooks for Claude Code, Codex and Antigravity
```

`formation init` looks for each client's configuration directory:

| Client | Directory it looks for | What it writes |
| --- | --- | --- |
| Claude Code | `$CLAUDE_CONFIG_DIR`, or `~/.claude` | the skill in `skills/formation/`, and hooks merged into `settings.json` |
| Codex | `$CODEX_HOME`, or `~/.codex` | the skill in `~/.agents/skills/formation/`, and hooks merged into `hooks.json` |
| Antigravity | `~/.gemini` | the Formation plugin in `~/.gemini/config/plugins/formation/` |

Without `--provider`, `init` considers each client whose directory exists, and its report says whether each one was installed or skipped, with the reason:

- **Installed.** The skill and hooks are written, or updated from an earlier `init`.
- **Skipped: plugin-managed.** The client already has a Formation plugin installed, such as one from `make update-plugins` or `agy plugin install`. That plugin supplies the skill and hooks, so `init` leaves them alone. The reason names the uninstall command that hands the client to `init`.
- **Skipped: refused.** Its directory is writable by group or other users, so `init` neither treats it as absent nor writes into it. The other clients still install. If no client can install, the command fails and names each refusal.

Without `--provider`, a client with no directory does not appear in the report. `--provider claude` (or `codex`, or `antigravity`) names the clients to install for, and the plugin skip still applies to a named client. With no `--provider` and no configuration directory found, the command fails with `no_provider`.

A rerun updates what it wrote and leaves your own edits alone. Then:

- **Codex** asks you to review and trust the hooks, once, and again whenever they change.
- **Every client** needs a new chat: an open chat keeps the hooks it started with.
- If `init` refuses a client because its directory is writable by others, run `chmod go-w` on that directory and rerun.

From a checkout, use `make update-plugins` instead; run it again after each pull.

To update, run `formation update`, or `formation update --check` to see what would change. It updates through npm when npm installed it. Otherwise it downloads the release, verifies the checksum and swaps the binary in place. It never replaces a build from a checkout, and never moves a newer build back. When it refuses, it prints the command to run instead.

## Room status

```sh
formation status          # seats, your inbox, open requests, watch reader, recent mail
watch -n 5 formation status   # keep it open in a pane
```

A terminal with no agent session is you, the admiral. When exactly one room is active, commands find it on their own. Otherwise add `--room <name>`; `formation roster list` names the rooms.

## Local inbox

Seats talk through a mailbox per room on this machine. Hooks deliver mail into each chat, so agents rarely read it by hand. You only see mail the chief sends you, and anything a request puts in your queue.

```sh
formation mail inbox                        # what is waiting for you
formation mail send chief --id hold-1 --body 'Hold the canon tag until I say so'
formation mail log --threads                # the room's conversations
formation mail show 42                      # one thread in full
```

Only the chief mails you. Other seats reach you through a request, which comes up in your inbox and in `request list`.

## Seat cards

Read any seat's card before joining the room or after returning to a session.

```sh
formation card show orbit-capt --room g-15
formation card show orbit-capt --json
```

The room comes from `--room`, the joined session, or the only active room for a terminal call. The card reads the current roster, grants and rule count. It also prints any lines filed for the seat. An older roster or an empty card produces a note on stderr. Apply a version 3 roster to supply the skill and house rules paths, crews and repository details. Routes are stored on apply for both versions 2 and 3. They describe intended recipients and grant no authority.

File lines for a seat below you on the roster's reporting line. The terminal admiral can file for any seat.

```sh
formation card set orbit-capt --room g-15 <<'EOF'
title: orbit-capt: Orbit delivery
handoff: the review queue is clear
order: watch the next drain
EOF
printf 'handoff:\n' | formation card set orbit-capt --room g-15
```

A label is at most 24 characters, with lowercase letters and single spaces between words. Supply one line per label. An empty value removes that line. Lines you omit keep their values. Room labels such as `record`, `crew` and `settles` are reserved. Each update applies as a whole, with up to 64 KiB on stdin and 8 KiB of filed text after the update. A change to a joined seat's card stores one notice with the changed labels. Use `card set --json` to see which lines changed and whether a notice was stored.

## Requests and authority

A request is a decision someone needs: an ask, two to four options and a recommendation. Ones waiting on you:

```sh
formation request list --waiting admiral
formation request show <request>
formation request settle <request> --option b --note 'Keep them separate'
```

You can also answer in chat. The chief then records your answer with its source.

A request's target workspace (`--workspace`) defaults to the asker's own workspace, or `all` when the asker has no workspace. Repeat `--binds <workspace>` on `formation request open` for every workspace the decision binds; with no `--binds`, it binds the target workspace. `request settle` needs a covering grant in every bound workspace and refuses otherwise with `not_authorized`.

When a request binds workspaces across two divisions, no chief reaches both, so the asker's chief holds it, asks each other bound chief to `request advise` on it, and passes it to you with every chief's recommendation on the record. Settling mails the asker, the captain of every bound workspace and the chief of every bound division once each with the request id on the envelope, so no chief relays a settlement by hand.

`request show` prints a human-readable `binds` line when the request binds more than one workspace or its only bound workspace differs from the target workspace, and JSON output always includes `binds`.

A settlement over several bound workspaces also records the winning entry for each, in workspace order and whatever order they were bound in: `request show` prints an `authority <workspace>: grant <id>|catalog, limit …` line for each, and JSON carries `settlement.workspaces` as `[{workspace, grant_id, limit}]`, where a null `grant_id` is a catalog default.

The settlement's own `grant_id` is then the lowest of them and its `limit` joins the distinct limits with `; `. A settlement over one workspace, and one stored before this record, has no `workspaces`.

A binding of `all`, whether explicit, defaulted from the target, or stored in an older request, cannot be settled using a seat's grant: Formation refuses with `room_wide_binding`. Ask the admiral to settle it, or open a new request naming each concrete bound workspace. Existing requests remain readable and can be settled by the admiral; existing settlements are unchanged.

A request on a record that already has a ruling is refused. `formation request open` checks its `--record` against the requests settled now: when one stands, it exits 1 with `ruling_exists` and prints the newest, with who settled it, the option and when, so you read the ruling before asking again. A settlement a reopen withdrew does not count. Repeat the open with `--after <request>`, naming the request the refusal printed, to open a follow-up anyway; any other value is refused with `ruling_exists` too, and `--after` on a record with no standing ruling is refused as `invalid_after`. `--settle` does not get past the check: an open that settles at once needs `--after` too. The match is on the same `--record` text only, so a ruling filed against another record, or given in chat and not yet recorded, is not seen. The audit log records the request `--after` named, and for a refused open only that a value was supplied.

`request list` puts blocking requests first, newest first within each group. When the room has more than one chief, it adds a `CHIEF` column after `HOLDER`: the chief of the division the asker belongs to, read from the roster, so you know whose chat holds the context. `--chief <seat>` lists only the requests whose asker's chief is that seat, and combines with `--waiting`, `--settled-by` and `--since`. With one chief there is no `CHIEF` column, and `--chief` names that chief. An asker the roster no longer places under any chief shows `-`.

```sh
formation request list --waiting admiral --chief 0-chief-web
```

`formation request carry --from <room>` copies open requests from an earlier room into the new one, keeping each id, history and holder that stays on the new roster. Settled requests are skipped, and requests already held by you (`admiral`) stay with you.

When a carried request's holder is missing from the new roster, it goes to the chief of the asker's division in the new roster, found by the asker's `reports_to` chain (or the sole chief in a one-chief room). When the asker is gone too, or has no chief in the new roster, it goes to you (`admiral`) and enters your inbox.

Authority comes from a built-in catalog: captains ship and land, the chief staffs, and design, breaking changes, direction, releases and operator actions stay yours. Credentials and grants are never delegated. A grant widens that for the day:

```sh
formation grant add --to chief --class operator --workspace all
formation grant list
formation grant revoke 3
```

A room's only chief settles its grants in every workspace. With more than one chief, each chief settles only inside its reach: the workspaces of the seats whose `reports_to` chain leads to it. That holds for a grant to the rank `chief`, for `all` or one workspace, for a grant to one chief's seat, and for the `staffing` default. No chief settles in a workspace nobody is staffed beneath it in; that decision stays yours. `grant list --seat <chief>` lists the workspaces of its reach where a room's only chief shows `all`, and `grant check` refuses the rest. Captains and the seats under them are unchanged.

```sh
formation grant check --seat 0-chief-core --class staffing --workspace site   # refused: site is another chief's
```

`grant list` shows what is entered. To see who settles what, ask by class, workspace, seat, rank or origin. A grant you entered for `all` reads `all` on every seat it reaches:

```sh
formation grant list --class operator            # every seat that settles `operator`, and under which grant
formation grant list --by class                  # every class, with the seats that settle it
formation grant list --by workspace --workspace site
formation grant list --by rank --origin room     # only the day's entries, by rank
formation grant list --by seat --seat orbit-capt --json
```

Every form of `grant list` follows one output mode. `--json` or `FORMATION_FORMAT=json` selects JSON for success and writes application refusals after argument parsing as JSON to stderr. In automatic mode, a piped refusal is JSON on stderr too; a refusal on a terminal is plain text. `FORMATION_FORMAT=human` prints a plain refusal even through a pipe. A nonempty list prints a table in non-JSON mode, whether stdout is a terminal or a pipe. An empty non-JSON list succeeds with empty stdout and a diagnostic on stderr; JSON mode emits the empty result as JSON.

Each line gives the seat, its rank, the workspace the grant was entered for, where it came from (`catalog`, `grant <id>`, `withhold <id>`), its origin and its limit. Grouped by class, a class nobody settles still shows with its default holder, unless `--seat`, `--rank`, `--workspace` or `--origin` narrows the view; `--class` keeps that class's group even when it is empty. With `--workspace`, each seat shows one line per class: the winner `grant check` selects for that workspace, by the same precedence (a seat entry before a rank entry, then a workspace entry before `all`, then room, house file, catalog). A seat-wide `all` grant therefore still beats a rank withhold entered for the workspace, and shows with the workspace it was entered for, `all`. `--origin` then keeps the winners from that layer, so an overridden entry never appears as effective. For example, with a withhold of `operator` entered for the `captain` rank in `site` and a grant of `operator` for `all` entered to `site-capt`, `grant list --workspace site --seat site-capt --class operator` shows only the `all` grant.

Standing grants and house rules belong in the house file, which you approve. The chief proposes changes to it as a diff; it never adds them by command. Rules describe how a seat works and grant nothing.

## Watching

A watch is a small script that a reader runs on a timer. When the script reports something new, the reader mails it to a seat. Captains set up their own watches for CI and the Orbit board. `formation status` shows whether a reader is live and how many watches are on. To see each watch from a terminal, name both a room and a seat. The watch commands have no admiral default and do not find the single active room on their own, so pass `--room <name>` (or set `FORMATION_ROOM`) and `--as <seat>`:

```sh
formation watch list --room <name> --as chief
```

The `RESULT` column says `read failed` when a probe breaks; the seat the watch reports to gets one mail about it. If watches are on and nothing is reading them, the seat a watch reports to and the seat that added it each get one notice saying so. Ask any live seat to restart the reader with `formation watch run`. At close, the chief runs `formation watch stop`, which stops the reader and its standbys and sends no notice; the watches stay in the set.

## Hooks

Hooks deliver mail into each chat: on your next message, and while an agent is idle.

- **Claude Code:** the idle hook waits up to 55 minutes and wakes the chat when mail arrives. Mail that arrives after the wait ends waits for your next message.
- **Codex:** mail arrives at the next turn. Formation also queues a wake for an idle Codex chat, but that is qualified only on the desktop build its trial used.
- **Antigravity:** mail arrives at the next turn and stop, with no idle wake.

A delivery carries as many whole messages as fit the client's limit and ends with a count of what's waiting; `mail inbox` shows the rest. `formation init` installs the hooks. They do nothing in a chat that hasn't joined a room.

## When something refuses

| Message | What to do |
| --- | --- |
| `room_required` | Several rooms are active, or none: add `--room <name>` (see `formation roster list`) |
| `seat_required` | The command needs a seat: run it from the agent's chat, or as yourself from a terminal |
| `seat_dir_unavailable` | The seat folder is too open: run the `chmod 700` the message prints |
| `admiral_via_chief` | Only the chief mails you. The seat should open a request instead |
| `no_roster` | The chief hasn't applied the roster yet: ask it to |
| `not_authorized` | The seat lacks the class. The message names who holds it. Settle it yourself or grant it |
| An `inbox.sqlite3` permission error in an old room | `chmod 600 <room>/inbox.sqlite3` |
| A new hook does nothing | Open a new chat. In Codex, trust the changed hooks |

## Reference

- `formation <command> --help` documents every flag and output.
- [Mail](../plugin/skills/formation/references/mail.md) and [running the shift](../plugin/skills/formation/references/run.md) describe the agents' side.
- Exact behaviour: [setup and update](design/setup/2_design.md), [admiral seat](design/admiral-seat/2_design.md), [mail log](design/mail-log/2_design.md), [watch](design/watch/2_design.md), [delegated authority](design/delegated-authority/2_design.md) and [rule catalog](design/rule-catalog/2_design.md).
- The roster format is in [the example](../examples/roster.json); `formation roster check < roster.json` validates one offline.
