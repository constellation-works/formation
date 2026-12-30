---
title: Formation — Watch set design
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-30
status: Accepted
feature: watch
doc_role: design
summary: The group watch set, leased reader and standbys, probe contract, notices and verification.
---

# Formation — Watch set design

Today the group stores each watch by recipient and name. In the unbuilt [standing-groups design](../standing-groups/2_design.md), those names would be local to a shift. A later shift could reuse them without inheriting the earlier watch.

[Overview](1_overview.md) · [Decisions](4_decisions.md)

## Shape

| Part | What it is |
| --- | --- |
| Watch set | The group's list of watches. Each is a name, a command, a recipient and an interval |
| Reader | One process that runs whichever watches are due and mails what is new. A second one waits as standby |
| List | One command that prints the set, each watch's last read and the reader's state |
| Check | A dry run of a probe that hands nothing over |

The general at a terminal may list and check watches, stop the reader, and remove a watch with an explicit `--to <seat>`. Add, pause, resume, run and wait require a joined seat; the general receives `seat_required`. Removing without `--to` also returns `seat_required`.

### The watch set

The set lives in the group's store beside the mailboxes. A watch is identified by its recipient and its name, so two lieutenants can each have a `ci`.

| Field | Meaning |
| --- | --- |
| name | 1 to 32 lowercase letters, digits or hyphens, as today |
| to | The joined seat that is mailed. Defaults to the seat that adds the watch. `general` is the exception: only a seat holding the colonel's rank in the applied roster may add or replace a watch for the general — `no_roster` without an applied roster, and `general_via_colonel` for any other joined seat once a roster is applied |
| command | Run through `sh -c`, in the working directory the watch was added from |
| every | Seconds between reads. Default 120, minimum 10 |
| state | `on` or `paused` |
| added by, added at | The seat that set it, and when |
| last read, last result | Written by the reader after each read |

```sh
formation watch add attention -- "$formation_skill/scripts/attention-read.sh" <hm_owner/ws_name selector>
formation watch add ci --every 300 -- "$formation_skill/scripts/ci-read.sh" <owner/name> <base branch>
formation watch add release --to <seat> --every 60 -- ./scripts/release-read.sh
formation watch pause ci
formation watch resume ci
formation watch remove release --to <seat>
```

`add` with a name that exists replaces that watch and keeps its remembered fingerprints. `remove` forgets them. A change takes effect at the reader's next pass, at most ten seconds later, and nothing restarts. Adding or replacing a watch for `general` requires the colonel's rank in the applied roster, as the `to` row says; the general's terminal can still remove such a watch with an explicit `--to general`.

A seat may change another seat's watch, so a change is not silent. The seat that receives the watch and the seat that added it are each mailed one line that names the watch, the change and the seat that made it. The seat making the change gets none, and neither does `general`. Adding the same watch again changes nothing and mails nobody. Neither does removing a paused watch, or any watch after `watch stop`, because nothing was being read.

### Groups

A watch command acts on one group, selected by the session's seat or `--group`. The set, the lease and the remembered fingerprints live in the group's records in `formation.sqlite3`, so nothing is shared between groups. Three rules follow from that:

- **The operator is `general`.** Only the active seat holding the colonel's rank may add a watch for `general` (`no_roster`, `general_via_colonel`), and the check runs again at each delivery. `admiral` is refused with `reserved_seat`.
- **A reader belongs to one occupant.** When its seat is handed to another session or retired, the reader, standby or wait ends with `unauthorized_session` and delivers nothing more. The new occupant starts its own.
- **Closing the group ends its reader.** The reader and its standbys exit normally, and the closed group takes no new watches.

A session from another group, an unbound session and a replaced session are refused before any command runs.

### The reader

`formation watch run` is the normal reader for a group. When none is alive, [a waiting Claude hook](#a-waiting-claude-hook-reads) reads instead. Nothing else executes the set's probes.

- **It runs what is due.** Each pass it reads the set, runs every `on` watch whose interval has passed, and mails new items to that watch's recipient. Probes run side by side with the 60-second limit they have today.
- **It holds a lease.** The reader records its seat, process id and a beat every 15 seconds. A second `formation watch run` finds a live lease and waits as a standby.
- **A standby takes over.** On a clean stop the reader releases its lease as it exits, and a standby takes it at its next one-second pass. When the beat is older than 45 seconds, a standby takes the lease in one transaction and reads on. The remembered fingerprints are in the group, so the change of reader sends nothing twice.
- **It stops on purpose.** `formation watch stop` leaves a mark in the group. The reader and its standbys exit at their next beat, and `run` clears the mark.

Each lieutenant starts `formation watch run` in the background at the start of a shift. The first one reads and the others stand by, so the set is read for as long as any one of them is alive.

A probe runs in the reader's environment, which may be another seat's shell. A probe that needs a tool or a token the reader lacks fails there, and that shows as `read failed` in the list. The recipient is mailed when the next read of that watch fails too.

### A waiting Claude hook reads

A Claude chat that has ended its turn keeps a Stop hook waiting for mail, for up to 55 minutes. While no reader is alive, that hook also reads the watches.

- **Who may.** The hook's seat receives or added a watch that is `on`, no `watch stop` mark is set, and no reader or standby is live. These are the seats that get the [stopped-reader line](#a-reader-that-stops), and each may already run `formation watch run`.
- **Who takes over.** The hook looks when it starts to wait and every 15 seconds after that. It takes the lease in one write transaction, so one hook reads and the others go on waiting for mail. A hook is never a standby.
- **`watch run` stays the normal reader.** Started while a hook reads, it stands by and takes over when the hook ends.
- **Mail comes first.** The hook ends when it has mail for its own chat, when its hold runs out, or when the chat closes. It then cancels its probes and gives the lease back. Another waiting hook looks within 15 seconds.
- **It does not outlive its chat.** The app ends the hook when the chat closes. If it does not, the hook sees that the process that started it is gone, and ends itself. A killed hook's lease runs out after 45 seconds.
- **It holds no seat back.** `mail leave` and `roster retire` do not count the reader lease of the seat's own waiting hook, because nobody can stop that hook by hand. The hook ends when its seat does.

Reading pauses when nobody waits: every chat is in a turn, or idle for more than 55 minutes. Codex and Antigravity hooks do not wait, so they never read.

### Seeing what is watched

`formation watch list` prints the reader's state and one row per watch. `--json` gives the same as a document.

```
reader: orbit-lt, pid 4711, last beat 4 s ago; standby: scribe-lt
NAME       TO                EVERY  STATE   LAST READ  RESULT       SENT  ADDED BY
attention  orbit-lt          120 s  on      38 s ago   ok, 3 items  5     orbit-lt
ci         orbit-lt          300 s  on      2 min ago  ok, 0 items  2     orbit-lt
ci         scribe-lt         300 s  on      2 min ago  read failed  0     scribe-lt
release    formation-lt      60 s   paused  2 h ago    ok, 0 items  1     0-colonel
```

With no live lease the first line reads `reader: none since <time>`.

### A reader that stops

A reader can end without a `stop`: its session closes, it is killed, or the machine sleeps. The hooks already run for every joined seat at each prompt and each stop. When the set has an `on` watch, no lease is live and no stop mark is set, the hook hands one line to each seat that receives or added an `on` watch, by the path mail takes:

```
watch: nothing has read this room's 4 watches since 03:40Z. Start a reader: formation watch run
```

Each seat gets the line once per stoppage. A seat that neither receives nor added a watch gets nothing. A Claude Stop hook that waits hands over no line, because it [reads the watches itself](#a-waiting-claude-hook-reads).

### Writing a probe

A probe prints one line per item as `<fingerprint><TAB><text>`. Exit 0 with no output reports a complete empty read. A non-zero exit reports a failed read.

Exit 0 may carry a first line `!formation-watch-partial <warning>` without a tab before one or more usable item lines. The reader delivers new items and one failure notice per episode, from the second incomplete read in a row. The first one shows only in `watch list`, because many are gone at the next read. A partial read cannot prove absence. `watch list` reports a partial result and `watch check` carries a JSON `warning` with the inspected items. A reader that predates partial results rejects the control line as invalid probe output.

`formation watch check -- <command>` runs the command once under the reader's limits and prints the parsed items, or the line that broke the contract. It hands nothing over and mails nobody, so a seat can test a script before adding it.

### A condition that returns

Today a fingerprint that was sent once is never sent again. In this design a fingerprint missing from two successful reads in a row is forgotten, and if the item comes back it is mailed as new. A failed or partial read cannot age an unseen fingerprint. A fingerprint seen during a partial read clears its prior absence count. An item that flickers for a single complete read stays quiet.

The cost falls on probes that list only part of a condition, because an unlisted item looks cleared. The shipped attention probe reads the first 20 items, so it changes to read them all.

That probe's fingerprint is Orbit's item ID and the severity. Orbit's own fingerprint also covers the reason and the next command. In group g-27 one item whose suggested command alternated between two texts was mailed eight times.

### Watch mail is data

A watch's mail carries text from outside the formation: a check's name, an attention item's reason. In a public repository the author of a pull request chooses the check names. The hooks hand all mail today under one heading that calls it a request from another session. Mail from a watch gets its own heading, which names the watch and the seat that added it and says the lines are probe output and no seat's request.

### The blocking form

`formation watch --probe <name>=<command>` without `--to` blocks until something is new and returns it to its caller. That remains as `formation watch wait`, for a caller outside a formation or one that wants the result in its own turn. The `--to` form is replaced by the set and the reader. Formation has no tagged release, so the old spelling is removed and not kept beside the new one.

### The plugin

- **Start.** A lieutenant that owns its workspace's attention adds the unit's two watches and starts a reader. The colonel may add its own probes.
- **Any seat, any time.** The skill says a seat may add a watch for something it waits on and removes it when it is done; a watch for the general follows the colonel-only rule above.
- **Close.** Each lieutenant pauses or removes its own watches. The colonel then runs `formation watch stop` and removes the rest. A live reader, or a watch that is on, stops a verified close. A paused watch does not. After close, only `list` and `check` still work.

### Passed over

| Alternative | Why not |
| --- | --- |
| Keep one process per seat and let it reread its probes | Each seat must keep its own process alive, and each death is silent. It fixes the first limit only |
| The hook starts a separate reader process | It could read past the hook's 55 minutes. But no chat would own it, it could run on after the app is closed, and only `watch stop` would end it. The waiting hook [reads itself](#a-waiting-claude-hook-reads) instead |
| An OS service per host | Installing one is the operator's act on each machine. Standbys cover a reader's death without it |
| A file that declares the set, loaded at start | A captain's set is two `add` lines in its brief. It returns when a set outgrows that |
| Mute for single items in the set | Fingerprints already stop repeats, and `pause` covers a whole watch. The sentry keeps its mute file |
| Mail when an item clears | It doubles the mail, and the seat working the item sees it clear. It returns if a seat is seen working an item that had already cleared |

## Decided

On 2026-11-26 (UTC) the operator approved all three recommendations.

1. **The shape is the set in the room,** one reader with standbys, and `watch list`.
2. **When no reader is left, the hooks tell the affected seats.** A reader started by a hook is trialled after the first build, and is added only if `gh` and `orbit` probes run in the hook's environment and the process outlives the hook. Both trials ran ([evidence](#hook-reader-trials-december-2026)). The operator allowed the change to the Claude hook on 2026-12-27, and the [waiting hook reads](#a-waiting-claude-hook-reads); no separate process is started.
3. **A cleared fingerprint is forgotten after two clean reads,** and the attention probe changes to read every item.

## Build

One task per item.

1. **The set.** The store's watch table and `add`, `remove`, `pause`, `resume`, `list`.
2. **The reader.** `run`, `stop`, the lease, standby and per-watch intervals. The blocking form moves to `wait`.
3. **Check.** `watch check`.
4. **Hooks.** The stopped-reader line, and the heading for watch mail.
5. **Returning conditions.** Forgetting, and the attention probe reads every item.
6. **Plugin.** Start, the briefs, close-out and the usage page.

## Verification

Each through the built executable, as the watch tests are today.

| Result | Check |
| --- | --- |
| A watch added while the reader runs is read with no restart | Add one with a probe that prints an item. Its mail arrives within the interval plus ten seconds, from the same reader process |
| A removed or paused watch is not read | Its probe leaves a file on each run. No new file appears after the change |
| One reader at a time, with takeover | Start two. One holds the lease. Kill it, and the other is reading within 60 seconds with nothing mailed twice |
| A deliberate stop is silent | After `stop`, both exit and no seat receives the stopped-reader line |
| A dead reader is noticed once | Kill every reader. The next hook event of a seat with an `on` watch carries the line, and its second does not. A seat with no watch gets nothing |
| `check` hands nothing over | Run `check`, then the reader. The reader still mails the items |
| A returning condition is mailed again | Present, absent for two reads, present: mailed twice. Absent for one read: mailed once. Failed reads between do not count |
| `list` reads true | A golden for the table and one for `--json`, with a live reader, a standby and no reader |
| A waiting hook reads when nobody else does | Two hooks wait and no reader runs: one reads, and each item is mailed once. Stop it, and the other reads. Kill that one, and a standing-by `watch run` reads. After `watch stop` no hook reads. A seat without a watch never does |
| A reading hook ends with its seat and its chat | Leave the seat, and end the process that started the hook. Both times the hook and its leases are gone within seconds |

### Hook reader trials, December 2026

- **2026-12-24, headless chat.** Claude Code 2.1.355 as bundled with the desktop app, one Stop hook with `asyncRewake`. `ci-read.sh` and `attention-read.sh` both exited 0 with a login shell's `PATH`. With only the system directories on `PATH`, `gh` and `orbit` were not found. Two children of the hook ran on for their full five minutes after the chat had closed.
- **2026-12-27, Claude Desktop chat.** The app gave the hook the login shell's full `PATH`. Both probes exited 0, and the attention read matched the same read from a shell line for line. The hook's parent was the chat's own `claude` process. Archiving the chat sent the hook `SIGTERM`, and it ended at once. Quitting the whole app was not tried.

Then one formation day: every captain's watches appear in `watch list` at the start and at the close, and the day's stopped-reader lines are counted.

## Concerns & Honest Limitations

- **One environment for all probes.** A probe that passes `check` in its author's shell can fail in the reader's. The failure is visible, and the fix is the seat's own reader or a probe that finds its tools itself.
- **A stored command runs later in another process.** Any process that can write the group can have the reader run a command. Today's group has the same boundary: every seat already runs a shell under the one OS account.
- **A reader in a session's background shell lives as long as that shell.** How long each provider keeps one alive after a turn is not measured. The standbys and the stopped-reader line are the cover, and the formation day measures how often they are needed.

## Task References
