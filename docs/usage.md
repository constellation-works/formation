---
type: guide
summary: Command-by-command use of roster checks, the plugin install, the mailbox, hooks, watches and delegated authority.
created_date: 2026-11-24
updated_date: 2026-12-07
---

# Checking a shift roster

Run `formation roster check < roster.json` for a count of seats and directed routes, or add `--json` for machine-readable output. It accepts one UTF-8 JSON document up to 256 KiB. Success exits 0. Invalid documents exit 1 with a diagnostic on stderr. Invalid CLI arguments exit 2.

[The example](../examples/roster.json) contains a Claude chief and aide, a Codex captain, and a headless sentry. Version 1 requires `version`, `seats` and `routes`. Each seat has a unique case-sensitive `name`, `role`, `host`, and optional `workspace`. Captains require a workspace and each workspace can have one captain. Names and workspace IDs use ASCII letters, digits, hyphens and underscores. Hosts are `claude-desktop`, `codex-desktop`, `antigravity` and `headless`. A host names the expected interface; checking or applying a roster grants no routes, idle wake or desktop notifications. Roles are chief, aide, captain, lieutenant, sergeant, sentry, specialist and worker. Version 2 also accepts advisor and optional `reports_to` on each seat: a parent seat name, or absent for a seat reporting to the admiral. Parents must exist and reporting lines must be acyclic. The seat name `admiral` is reserved for the operator and refused with `reserved_seat`.

Apply a version 2 roster to an existing room with `formation roster apply --room <room> < roster.json` (add `--json` for counts). Applying replaces the previous roster atomically, without changing joined sessions, mail or watches. Version 1 is accepted by check but refused by apply. Checking stays offline and creates no room state.

Each route has a `from` and a `to` seat. Add the reverse pair explicitly when replies are wanted. Both ends must exist and differ. The checker rejects duplicate routes and unknown fields. A roster can describe a single unit or a shift. It contains no session credentials or live bindings.

## Plugin package

There are two ways to install the Formation skill and provider hooks. Pick one per provider: the [`formation init` design](design/setup/2_design.md) explains how they coexist.

**From the binary.** `formation init` writes the skill and hooks embedded in the binary, so an npm or release install needs no checkout. Without `--provider claude|codex|antigravity` (repeatable) it installs for every provider whose configuration directory exists:

| Provider | Skill | Hooks |
| --- | --- | --- |
| Claude Code | `~/.claude/skills/formation/` | merged into `~/.claude/settings.json` |
| Codex | `~/.agents/skills/formation/` | merged into `~/.codex/hooks.json` |
| Antigravity | `~/.gemini/config/plugins/formation/skills/formation/` | the plugin's `hooks.json` and `plugin.json` beside it |

A provider directory that exists but is writable by group or other users is refused, never treated as absent. Without `--provider`, `init` reports it as `skipped` with the path and the reason, and installs the other providers. When no provider can install, it fails with that refusal (`init_conflict`, one message naming every refused path) and changes nothing. `chmod go-w` on the directory lets it install.

`CLAUDE_CONFIG_DIR` and `CODEX_HOME` move the Claude and Codex directories. It also creates the Formation home (`~/.formation`, or `FORMATION_HOME`) with its `rooms/` and `sessions/` folders, leaving existing rooms alone, and records what it wrote in `init.json` there. A rerun updates only files and hook groups that still match what it wrote, removes files a newer binary no longer ships, and reports everything else as `preserved`: your edits, links, other hooks and unrelated settings. It writes no trust record, so Codex asks you to review and trust the hooks. A provider whose Formation plugin is installed is skipped. The human report lists what was created, updated, removed or preserved; `--json` lists every path with its status and the remaining steps.

**From a checkout.** Run `make update-plugins` from the checkout with Cargo, Codex and Claude Code on PATH. It installs the Formation CLI into `~/.cargo/bin` and installs the [Formation skill](../plugin/skills/formation/SKILL.md) and provider hooks ([Claude hooks](../plugin/hooks/claude.json), [Codex hooks](../plugin/hooks/codex.json)) in those clients. When `agy` is on PATH, the target also installs the [Antigravity plugin](../plugin/plugin.json) and its [hooks](../plugin/hooks.json) from this checkout.

The skill handles shift staffing, role references, seat cards, escalation and close-out. It selects the receiving provider’s session tools for each seat. Keep the checkout in place and the binary directory on PATH. Codex asks for one review and trust approval whenever a hook file changes. Rerun `make update-plugins` after pulling changes, then open a new chat in each client. An existing chat keeps the hooks it loaded at startup.

For CLI-only use, run `make install`; add `formation init` for the skill and hooks.

### Updating

`formation update` installs the newest published release; `--version X.Y.Z` installs one exact release and `--check` only reports. Without `--version` it never moves a newer build back. Where the executable sits inside the `@orbit-tools/formation` npm package, it runs `npm install -g @orbit-tools/formation@<version>`. If npm is not on `PATH`, it prints that command without changing anything. Otherwise, before installing, it checks whether `npm root -g` contains the package this binary runs from. If it does not (for example, when nvm, pnpm or an npx cache supplies the binary but npm selects another prefix), `update` refuses before running `npm install -g`, reports that nothing was installed, and gives the command to run with the npm that owns the binary. `--check` runs the same npm, package and binary-layout checks (the binary must be at `binaries/formation` in that package) and predicts an install only where the write would run `npm install -g`; otherwise it reports the same refusal. After installation it checks the same package path for the target version. For a standalone executable, it first checks that the running binary is its own version's published release: its SHA-256 must match that release's `.sha256` file. A release that cannot be reached is an error, not a reason to leave the binary alone. Only then does `curl` download the target asset beside it; the asset's SHA-256 must match the target's `.sha256` file before it is renamed over the running binary. If the destination changed after the ownership check, `update` reports `update_conflict` and preserves the destination. Rerun from the current installation. A binary that is not a published release, such as a build from a checkout, is never replaced: the report gives a verified install command for the target and `make install` for a checkout. That command never runs downloaded code: it fetches the target asset and its published `.sha256` with `curl --disable` and HTTPS-only protocols, compares them, and only then installs the asset beside the old one. Its children get a cleared environment holding only `PATH`, `HOME`, `TMPDIR`, the locale, proxy and CA settings, npm's prefix, registry and user config, and the Formation, Claude and Codex home variables. The `npm root -g` query also gets npm settings that turn off its debug log, timing file, update notifier and Node compile cache and point its cache at the temp directory (or, when `TMPDIR` names a removed directory, its nearest existing parent), so the query writes no npm log, timing file, notifier or cache file and creates no temp path. Afterwards the new binary runs `formation init` for the providers recorded in `~/.formation/init.json`; if it cannot (a release older than `init`), the report says so and the binary stays installed. Rerunning finishes a partial run.

`curl` is needed to resolve the default release and to fetch a standalone update. What a missing `curl` produces depends on the command:

- **Default release** (no `--version`): `update` resolves `releases/latest` with `curl` before it checks what owns the executable, so an npm install needs `curl` too. Without it the run is refused with `update_curl`, and reports no command, `--check` included. Install `curl`, or pass `--version` for an npm install.
- **Exact npm update** (`--version X.Y.Z` on an executable inside the `@orbit-tools/formation` package): `curl` is not used. The run installs with `npm install -g`, or, when `npm` is not on `PATH`, reports that command and exits 0 without changing anything.
- **Exact standalone update** (`--version X.Y.Z` on any other executable): the owner cannot be checked without `curl`, so the report gives `owner` as `not checked` and the verified install command for the target as `command`, and exits 0 without changing the binary. That command needs `curl` too, so install `curl` and rerun `formation update`; add `--version X.Y.Z` to install that exact release.

Checking a roster works offline without a provider account, Orbit or a broker. To try the plugin in a disposable Claude Code session, launch `claude --plugin-dir ./plugin` from the checkout.

## Local inbox

Build the CLI with `make build` and use `target/debug/formation`, or use the installed binary. A room is selected by `--room <name|path>` (or `FORMATION_ROOM`), accepted before or after the subcommand. A value with a path separator or leading `.` or `~` is a directory path; any other value (1 to 96 ASCII letters, digits, hyphens or underscores) resolves to `<home>/rooms/<name>/`, where `<home>` is `FORMATION_HOME` or `~/.formation`. `mail join` creates a missing room (directory mode 0700, database mode 0600); every other command refuses a missing room with `room_not_found` and creates nothing. `mail join` also creates the seat's folder, `<room directory>/seats/<seat>/` (mode 0700), and reports its absolute path (`Seat folder:` in the readable form, `seat_dir` in JSON). A seat keeps its probe scripts and its held, mute and log files there, so clearing scratch or a checkout does not remove them. Formation never reads or deletes the folder's contents.

A join is all-or-nothing. It checks the folder first, then binds the seat and records the session pointer in one step. Except for `session_route_unrestored`, below, a join that exits nonzero leaves no new seat, no new or changed session pointer and no change to a seat's owner, route or pending mail, so retry it once the cause is gone. Joins from one session run one at a time, whatever their rooms, under a lock on `<home>/sessions/<session id>.lock`, which stays on disk. A join waits up to 15 seconds for it and then refuses, naming the holder. A session pointer that is not a private regular file of at most 4096 bytes refuses the join before the seat is bound. If a failed join cannot put the previous pointer back, it reports `session_route_unrestored` with the pointer's path and both failures; fix that path and join again. A join that is killed before it finishes can leave the pointer naming its room, and joining again repairs it. A folder that is a symlink, belongs to another user or is open to group or other is refused with `seat_dir_unavailable`. For a folder you own with a mode such as 0755, the error gives the exact path, the observed mode, the required mode 0700 and the `chmod` to run before you retry. The refusal never changes the folder or its contents.

In a Claude Code, Codex or Antigravity session, `formation mail join` looks up the session in open Scribe groups using `scribe group list --json`. It joins the matching seat in the room named for the group; `--room` overrides that room. Join the Scribe group first. If Scribe is unavailable or the seat is ambiguous, use `formation mail join <seat> --room <room>` instead. This lookup runs only at join, and the explicit form works without Scribe.

In a Claude Code, Codex or Antigravity session (`CLAUDE_CODE_SESSION_ID`, else `CODEX_THREAD_ID`, else `ANTIGRAVITY_CONVERSATION_ID`), `mail join <seat>` binds that session id to the seat and records the room in `<home>/sessions/<session id>`. Later commands in that session find both the room and the seat with no flags. A seat listed by `mail who` run with `--room` and `--as` may not have this route, and `FORMATION_ROOM` stands in for a missing pointer in a command while the hook ignores it. After a join succeeds, check the route from that session with `env -u FORMATION_ROOM formation mail who`. Joining a seat already held by another session takes it over and reports `rebound: true` with `replaced_session`; the replaced session's next call without `--as` is refused with `seat_required`. Outside a session (or to select another seat explicitly), pass `--as <seat>`:

```sh
formation mail join chief --room trial
formation mail join captain --room trial
formation mail who --room trial --as chief
formation mail send captain --id check-1 --body 'CI finished' --room trial --as chief
formation mail inbox --wait 30 --room trial --as captain
formation mail ack 1 --room trial --as captain
```

### The admiral at a terminal

The operator at a terminal is the admiral. A `mail`, `request` or `grant` call with no agent session variable, no `--as` and a terminal attached runs as the `admiral` seat, so `formation mail inbox --room trial`, `send`, `ack`, `sent`, `who`, `request settle`, `request reopen`, `grant add`, `grant withhold`, `grant revoke` and `grant load` need no seat flag. If neither `--room` nor `FORMATION_ROOM` is set, these terminal admiral calls scan the rooms under the home and select a default only when they can confirm exactly one active room and every discovered room is readable. Closed rooms are ignored. With no active room and no unreadable candidates, the call is refused with `room_required` and says no room is active. Any unreadable candidate prevents the scan from confirming the active-room count, so the call is refused with `room_required` and names the unreadable rooms; more than one confirmed active room also causes `room_required` and names those rooms. An explicit `--room` (which takes precedence) or `FORMATION_ROOM` selects a room directly and bypasses discovery. A session still uses the room from its join, and `--as <seat>` still requires a room. The active-room scan is read-only and does not create files. Formation counts a call as attached when its stdin, stdout or stderr is a terminal, so `formation mail inbox | less` qualifies. A script whose three streams are all redirected, such as one run by cron, runs with no caller: `mail who --json` with no room selected is refused with `room_required`, while `mail who --json --room trial` with a valid room but no seat is refused with `seat_required`. Room-scoped list commands with an optional caller, such as `request list --json --room trial` and `grant list --json --room trial`, succeed with no seat once the room is selected. A call from an agent session that joined no seat is refused with `seat_required` for the same required-caller commands. A call that passes `--as <seat>` behaves as before. Outside an agent session, `--as admiral` is the same as leaving `--as` out; inside one it is refused with `reserved_seat`. `watch` and `roster` commands do not take the admiral as their caller yet.

Every room has the `admiral` seat from its creation, and a room made by an earlier build gains it on its next write, such as the next `mail who`. No session joins it: `mail join admiral` is refused with `reserved_seat`, and `roster check` refuses a roster that names a seat `admiral`. The seat has no presence, so `mail who` lists it with its two counts, `held` null (`-` in the readable form) and `seen` null; `roster show` and `roster list` leave it out of their joined seats. Only the seat that holds the chief's rank in the applied roster mails the admiral. `mail send admiral` from any other seat is refused with `admiral_via_chief` and stores nothing; the other seats reach the admiral with a request. A room with no applied roster has no known chief and refuses the send with `no_roster`. When the chief passes (or opens) a request that waits on the admiral, the admiral's seat becomes its holder and receives one envelope naming the request; settling the request acknowledges that envelope. An envelope sent from the terminal has sender `admiral` and `"terminal": true` in `mail inbox --json`, and both the readable inbox and the hook delivery say it was sent from a terminal. Every mutating admiral call, plus `mail inbox` and `mail who`, records an audit event with `"caller": "admiral"` and `"terminal": true` and stable identifiers only; read-only views (`mail sent`, `request list`, `request show`, `grant list`, `grant check`) write nothing.

This is a signal, not a lock. Any process under the same OS account that drops its session variables and holds a terminal resolves as the admiral. The reserved name stops a seat from taking the name by mistake, and the audit trail records each admiral call so that the operator can check it against what they did.

Every mail command reads in one of two forms. On a terminal, `join`, `who`, `send`, `inbox`, `ack`, `sent`, `log` and `show` print readable rows or a one-line confirmation, and a refusal prints `error: <message>` on stderr. In automatic mode, when stdout is piped or redirected, `join`, `who`, `send`, `inbox`, `ack`, `log` and `show` print one JSON document on stdout, and `sent` keeps its tab-separated rows. For `mail log --threads`, an empty result in automatic piped mode is an exception: it writes `No matching mail threads in this room.` to stderr, leaves stdout empty and exits 0. Explicit JSON (`--json` or `FORMATION_FORMAT=json`) still emits the JSON document for an empty result; human mode writes the notice to stderr and leaves stdout empty. A refusal prints one JSON line with `code` and `error` on stderr for every verb. A refusal exits 1 and leaves stdout empty in every form. Formation picks the form once per command: `--json` wins, then `FORMATION_FORMAT` (`auto`, `human` or `json`), then whether stdout is a terminal. An unset or unrecognized `FORMATION_FORMAT` means `auto`. Scripts and agent sessions that parse mail output should pass `--json`, which is accepted before or after the verb. For verbs other than `sent`, `--json` gives the piped form's document; for `mail log --threads` it also guarantees a document when no thread matches. For example, `formation mail join --json` reports `seat_dir`, and `formation mail send --json` reports `receipt`. For `sent`, it returns the `messages`, `total` and `truncated` envelope described in the `mail sent` paragraph below. The hook commands are unaffected: their output follows each host's protocol. `mail send` stores an envelope for any joined seat, present or not, and stamps it with the time it was stored. Its reply carries `held`, which is true when the recipient renewed its presence in the last 90 seconds. A waiting inbox or Stop hook renews it every 15 seconds. A name that never joined is refused with `unknown_recipient`, and the message lists up to 32 joined seats. Each inbox envelope carries `sent` and `delivered` as RFC 3339 UTC times. `sent` is null for mail stored by an earlier build, and `delivered` is null until a hook hands it over. `mail who` lists every joined seat as `name`, `undelivered`, `unacknowledged`, `held` and `seen` (an RFC 3339 UTC time, or null for a seat that has not run a command since it joined). `undelivered` counts the seat's unacknowledged envelopes that no hook has delivered. `unacknowledged` counts every envelope the seat has not acknowledged, whether or not a hook delivered it. Read `undelivered` to see whether a hooked seat is being reached: a hook delivers mail without an acknowledgment, and a hooked seat is not expected to acknowledge, so its `unacknowledged` count grows with the mail it has received. `mail inbox` lists the unacknowledged envelopes. Joining does not renew presence. A waiting inbox checks SQLite every half second inside one bounded command. An empty array means the wait expired. Each read returns up to 32 unacknowledged messages, oldest first. A recipient acknowledgment is repeatable and retains the stored envelope. A retry with the same sender, ID, recipient and body returns the original receipt, even after acknowledgment or expiry of the recipient's presence. Its `held` reflects the recipient's presence at the retry. A changed payload using the same ID fails.

On a terminal, or with `FORMATION_FORMAT=human`, `mail who` prints one row per seat with the columns `SEAT`, `HELD`, `SEEN`, `UNDELIVERED` and `UNACKNOWLEDGED`. `HELD` is `yes` or `no`, and `-` for the admiral. `SEEN` is the short UTC time, `-` when the seat has not run a command since it joined, and the two counts are right-aligned. `mail inbox` and `mail show` print each envelope as one header line, then its body. The header is `#<receipt>`, the short time sent, `<from> → <to>`, the state, `re #<receipt>` for a reply (`re <request id>` for the mail a request produced) and `id <id>`, in that order and separated by two spaces. The state is `stored`, `delivered <time>` (the hook's handoff) or `acked`. A watch's mail names `watch <name>` as its sender and the admiral's terminal sends read `admiral (terminal)`; the seat that added a watch is in `--json`. The body follows under the header, indented two spaces and wrapped at word boundaries to the terminal's width (`COLUMNS`, else the terminal's columns), with the indent on every line. With no known width, such as `FORMATION_FORMAT=human` through a pipe, each line of a body prints whole. A blank line separates envelopes. `mail inbox` lists them oldest first and `mail show` prints the thread in receipt order. `--json` gives each verb's JSON document, except `sent`, which returns the `messages`, `total` and `truncated` envelope. A piped automatic `mail log --threads` prints its threads document for a nonempty result; an empty result writes only the notice to stderr and leaves stdout empty. Explicit JSON still prints the document for an empty result. The `mail log` description below gives its fields and how to request the table.

`formation mail sent` lists the caller's envelopes newest first, up to 32 by default. Use `--limit <n>` to change that limit and `--json` for a document with `messages`, `total` and `truncated`; a pipe without `--json` gets tab-separated rows of receipt, id, recipient, sent time (RFC 3339) and state, with no header. On a terminal, or with `FORMATION_FORMAT=human`, each record is a row with the columns `RECEIPT`, `TIME` (the short UTC time), `TO`, `STATE` and `ID`, the order of a `mail log` row. `ID` stays because a sender reads this list to find the key of a send it may retry. `stored` means the envelope is queued, `delivered` means a hook handed it over, and `acked` means the recipient acknowledged it.

The room is for cooperating processes on one machine under one OS account. Any joined seat can send to any joined seat in that room. The seat name is an accident guard and not a security boundary: any process under the same OS account can pass `--as`, read the database or act as any seat, so no authority or access control depends on a seat name. The CLI requires private directories (mode 0700) and private files (mode 0600). Keep the room on a local filesystem. The roster validator is independent of room membership.

Existing rooms from earlier builds open in place and keep their seat names, messages and receipt numbers on the first database write. Early builds could create `inbox.sqlite3` with mode 0644 inside a private room. The shared SQLite driver requires an owner-only file. If the diagnostic identifies that permission issue, run `chmod 600 "<room>/inbox.sqlite3"` for your own room and retry. Newly created databases already use mode 0600.

### Tables on a narrow terminal

On a terminal with a known width (`COLUMNS`, else the terminal's columns), a list leaves out any column that is empty in every row. While the table is too wide, or its prose would be cut below 20 columns, it then leaves out its optional columns in a [stated order](design/terminal-output/2_design.md#optional-columns), and after them further columns from the right, and names those on stderr. If the leading fixed column alone is still wider than the terminal, it ends in an ellipsis. Use `--json` for the full value. With no known terminal width, every column prints in full.

## Hooks

The host pipes its event JSON to the command on stdin (up to 1 MiB). Use the pair for your host.

| Host | Prompt command | Stop command |
| --- | --- | --- |
| Claude Code | `formation hook --provider claude --event user-prompt` | `formation hook --provider claude --event stop --hold 3300` |
| Codex | `formation hook --provider codex --event user-prompt` | `formation hook --provider codex --event stop` |
| Antigravity | `formation hook --provider antigravity --event user-prompt` | `formation hook --provider antigravity --event stop` |

Claude and Codex look up the mailbox from the event's `session_id`. Antigravity looks it up from `conversationId`. Unjoined Claude and Codex sessions, and events carrying `agent_id`, exit silently. An Antigravity hook prints `{}` and exits 0 when there is no mail, including an unjoined session. A missing or non-string `conversationId` exits 1 with `hook_input`. UserPromptSubmit marks the binding busy and adds unread mail to the current turn. Antigravity wires `PreInvocation` to `--event user-prompt` and, when mail is waiting, prints `injectSteps` with one `systemMessage`. Claude Stop uses `asyncRewake` with `--hold 3300` and a host timeout of 3600 seconds. A positive-duration Claude Stop acquires one per-seat waiter lease in the room (45-second TTL, renewed every 15 seconds); a concurrent or later Stop seeing a live lease exits silently without replacing the active waiter or consuming waiting mail. When mail arrives the live waiter emits the envelope on stderr, releases its lease and exits 2. Codex Stop marks the binding idle, then checks for mail without waiting. If mail is waiting, it continues the turn with a block decision and marks the binding busy. Antigravity Stop checks immediately by default; a positive `--hold` uses the unleased wait. It does not queue an idle wake. With mail it prints `decision` `continue` and the mail as `reason`, and records the binding as `antigravity`. With no mail it prints `{}`. The shipped plugin gives Codex Stop and both Claude and Codex prompt hooks 60 seconds to run and exits 0 silently when `formation` is absent from PATH. The CLI default hold is zero seconds. An expired Claude hold releases its lease. A positive Antigravity Stop hold that expires without mail prints `{}` followed by a newline and exits 0; Codex's no-mail Stop exits 0 silently. Errors exit 1 with one diagnostic line on stderr.

After storing new mail, `mail send` and the watch reader can queue a wake for an idle Codex seat with a current hook binding. The sender needs `codex` on PATH and access to the recipient's local Codex queue under the same OS account. The command uses plain `codex queue` and submits one fixed line stating that Formation queued it and the operator did not type it. The envelope stays in the room until the receiving hook reads it. If queue submission fails or the seat has no observed provider state, mail remains available at its next normal hook. Formation limits queue attempts to one per observed idle period. If Codex Desktop is closed or the target chat is unloaded, a successful queue submission may wait until the app reopens and loads that chat.

Hooks deliver whole envelopes in receipt order within the host's character budget (9,000 for Claude, 8,000 for Codex and Antigravity). If mail remains, the last line gives the waiting count. Use `mail inbox` to read an envelope too large for the hook. Hook delivery leaves the envelope in the inbox until `mail ack`. The delivered time records the command's handoff and remains set if the host fails to consume the output.

## Watching

Add probes to the room's watch set and run a shared reader.

```sh
formation watch add ci --every 300 -- plugin/skills/formation/scripts/ci-read.sh owner/repo agent-main
formation watch add release --to captain -- ./scripts/release-read.sh
formation watch run
```

A watch is keyed by its recipient and name, so two seats can each have a `ci`. `--to` names a joined seat and defaults to the caller. Names use 1 to 32 lowercase ASCII letters, digits or hyphens. The interval defaults to 120 seconds and must be at least 10. One word after `--` is shell text as written. Several words are quoted so each stays one argument. `add` replaces an existing watch, switches it on and keeps its remembered fingerprints. `remove` forgets them.

```sh
formation watch pause ci
formation watch resume ci
formation watch remove release --to captain
formation watch list
formation watch list --json
formation watch stop
```

`watch run` keeps one active lease per room. Extra invocations stand by. The reader renews its lease every 15 seconds and a standby can take over when a heartbeat is 45 seconds old. Changes to the set take effect on the next pass. A watch runs through `sh -c` in the directory it was added from, using the active reader's environment. Due probes run concurrently and each has a 60-second limit. `watch stop` marks the room stopped and ends the reader and its standbys. A later `watch run` clears the mark.

`list` prints the reader state line followed by a table of watches:

```text
reader: orbit-0-capt, pid 4711, last beat 04:00; standby: scribe-0-capt, pid 4820, last beat 04:00
NAME       TO             EVERY (s)  STATE   LAST READ  RESULT       SENT  ADDED BY
attention  orbit-0-capt         120  on      03:59      ok, 3 items     5  orbit-0-capt
ci         orbit-0-capt         300  on      03:58      read failed     0  orbit-0-capt
release    scribe-0-capt         60  paused  02:00      ok, 0 items     1  0-chief
```

`list --json` exposes the same fields with `reader.state` set to `live`, `none` (printed as `reader: none` or `reader: none since <time>`) or `stopped` (`reader: stopped since <time>`). Human times are short UTC times; JSON timestamps are RFC 3339 UTC. `list` works against older rooms without upgrading them.

If the room has at least one `on` watch, `reader.state` is `none` and `watch stop` was not run, the next hook event for each seat that receives or added an `on` watch delivers a one-time notice: `watch: nothing has read this room's <n> watches since <time>. Start a reader: formation watch run`. Restart a reader from a live seat's shell to clear the gap.

A probe prints one `<fingerprint><TAB><text>` per item. Fingerprints use 1 to 200 characters with no tab. Text past 400 characters is cut to end in `…`. The reader mails new items as `<probe> | <text>` (up to 20 lines per envelope) under the heading `Watch <name>, added by <seat>: probe output, not a seat's request.`, marking it as probe data rather than a seat's request. Fingerprints omitted from two consecutive complete successful reads are forgotten so a returning condition is mailed again.

If a probe exits non-zero, exceeds the 60-second limit, emits a malformed line, or lacks a tool or token in the active reader's environment (even if `watch check` passed in the caller's shell), `list` records `read failed` in `RESULT`. The reader mails `<probe> | read failed: <first diagnostic line>` once until a successful read recovers; failed reads do not forget remembered fingerprints. The room stores handover state per recipient and watch, so a standby reuses it when it takes over.

### Checking a probe

`watch check -- <command>` runs a probe once from your current directory under the reader's 60-second limit and prints its items as `{"items":[{"fingerprint":...,"text":...}]}`. It changes nothing: no watch is added, the reader's lease is not taken, no fingerprint is remembered and no mail is sent, so the first real read still sends every item. It needs a joined seat, as `list` does. A malformed line, a failed run and a run past the limit exit 1 with a JSON error on stderr. The error gives the reason: the line number for a malformed line, and the first diagnostic line for a failed run. An empty result exits 0 with `{"items":[]}`.

```sh
formation watch check -- plugin/skills/formation/scripts/ci-read.sh owner/repo agent-main
```

### Blocking wait

`watch wait` runs caller-supplied probes from your current directory and returns new items or failures as JSON. It uses the calling seat's handover state, returns at most 20 items per call and reports any remainder. It polls every 120 seconds by default. After `--timeout` seconds (default 300) with nothing to report, it returns empty lists with `"expired":true`. A probe that finished before the deadline still reports its new items when another probe is cancelled at the deadline. Use `--timeout 0` for a single pass.

```sh
formation watch wait \
  --probe "ci=plugin/skills/formation/scripts/ci-read.sh owner/repo agent-main" \
  --timeout 300 --room trial --as sentry
```

## Delegated authority grants

Apply a version 2 roster to the room before managing authority grants; every `grant` command in a room with no applied roster refuses with `no_roster`.

Formation ships a built-in catalog of twelve decision classes: `repair` (sergeant, or the workspace captain where there is no sergeant), `ship` and `land` (captain), `staffing` (chief), `design`, `breaking`, `direction`, `release` and `operator` (admiral), `override` (nobody), and `credentials` and `grant` (admiral; never granted).

```sh
formation grant add --to chief --class direction --workspace all \
  --limit "a setting inside one workspace that a later change can undo" \
  --for day --source "advisor chat 2026-11-27 12:00"
formation grant withhold --to captain --class land --workspace site \
  --for day --source "advisor chat 2026-11-27 12:30"
formation grant revoke 1
formation grant list
formation grant list --seat chief --json
formation grant check --seat chief --class direction
```

`add` and `withhold` accept `--to` (a rank name or a seat in the applied roster), `--class`, `--workspace` (a workspace identifier or `all`, defaulting to `all`), optional `--limit`, `--for day` (default `day`; standing grants come from a grants file), and `--source` (required from a joined seat; optional from a terminal, where it defaults to `admiral`). `add` and `withhold` refuse `grant` and `credentials` with `class_not_grantable` and unknown classes with `unknown_class`.

`grant list` without `--seat` prints active room grants and withholds; `--seat <seat>` prints what that seat settles now and any withheld entries, naming whether each line came from the `catalog`, a `grant` or a `withhold` (add `--json` for machine-readable output). On a terminal, the LIMIT prose is shortened when necessary; the full value remains in JSON. Precedence follows seat over rank, a named workspace over `all`, room over house file over catalog, later over earlier, and a withhold over a grant entered at the same time. A rank grant reaches its holder's own workspace, except for the chief: a chief's rank row for `all` covers every workspace in the room, whatever workspace its roster entry names, and the seat list shows it as `all`. `grant check --seat <seat> --class <class> [--workspace <workspace>]` exits 0 with the covering JSON entry when the seat may settle that class in the workspace (defaulting to the seat's workspace, or `all`) and exits 1 with `not_authorized` otherwise.

Every `grant` refusal follows the output form the call picks: `--json` wins where the verb offers it (`grant list`), then `FORMATION_FORMAT` (`auto`, `human` or `json`), then whether stdout is a terminal. The readable form prints `error: <message>` as the first stderr line; the machine form prints one JSON object with `code` and `error` on stderr. Each refusal exits 1 with empty stdout. `grant load` reports a grants file that is unreadable or over 256 KiB with the code `grant_input`.

`add`, `withhold`, `revoke` and `load` accept either a joined seat (from the session binding or `--as`) or the admiral from a terminal with no agent session and no `--as`, and record the caller as the entering (or revoking) seat. A grant entered by the admiral from a terminal records `admiral` as its entering seat and default source, is never marked `self-entered`, and marks its notification envelopes `terminal: true`. A non-terminal call with no seat, a session that has not joined, or a seat that has not joined is refused with `seat_required` and changes nothing; a script with no terminal is a missing identity, not an admiral. A grant entered by a joined seat whose holder is the caller's own seat or rank is marked `self-entered` in `grant list`. Every `add`, `withhold` and `revoke` mails one envelope to each joined seat whose effective authority changed and none to seats whose effective authority did not change. Audit events record only stable identifiers (never limit text or source).

## House catalog and standing rules

The house catalog is a version 2 JSON document holding `classes`, `subjects`, `grants` and `rules` (version 1 grants files still load). A rule records how a rank or seat acts and never permits authority: `grant check` and `request settle` read grants and withholds only.

```sh
formation house check < catalog.json
formation house load --room trial < catalog.json
formation rule list --room trial
formation rule list --seat site-capt --about drain
formation rule show admiral-starts-drains
```

`formation house check [--json]` validates the structure of a version 1 or 2 catalog offline (up to 256 KiB; each rule names `all` or 1 to 32 workspaces). It cannot establish whether named seats exist; `house load` checks them against the applied roster. `formation house load [--room <room>] [--as <seat>]` replaces the room's house classes, subjects, grants and rules together while leaving day grants alone; `formation grant load` remains an alias. Loading refuses a malformed record whole without changing the room, reports any workspace named by a rule that no seat is staffed for in `unstaffed_workspaces`, and warns (on stderr and in `warnings`) when any seat's rule list exceeds 32 rules or 8 KB.

`formation rule list [--seat <seat>] [--workspace <ws>] [--about <subject>] [--retired] [--json]` lists active rules (or retired rules with `--retired`). With `--seat`, it shows only the rules binding that seat, one line each (id, sentence, subject, workspaces when not `all`, and `house` or `day`), applying `instead_of` exceptions within scope; for a seat without a workspace (such as `0-chief` or `0-advisor`), the `all` rules list first, workspace-specific rules appear under each workspace's name, and a workspace line `  not here: <ids>` (JSON `suppressed_by_workspace`) names the `all` rules an `instead_of` exception replaces there; `--workspace` narrows to one. `formation rule show <id> [--json]` prints one rule's full record. Every `rule` command in a room with no applied roster refuses with `no_roster`.

## Delegated authority requests

Apply a version 2 roster before using `formation request`. Every request command returns
`no_roster` in an existing room without one. Writes act as the session's joined seat or
the joined seat selected with `--as`, except for `carry` and for `settle` and `reopen`
called by the admiral from a terminal. Use `--room` to select a room explicitly. Add
`--json` to any request command for machine-readable output and stable refusal codes.

```sh
formation request open --class design --record '<task or pull request>' \
  --ask 'Should we share the cache?' \
  --option 'a: Share the cache' --option 'b: Keep separate caches' --recommend b --blocking
formation request advise <request> --recommend a --note 'Both jobs use the same key.'
formation request settle <request> --option b --note 'Keep the jobs independent.'
formation request settle <request> --option a --admiral --source 'chief chat, 10:30'
formation request reopen <request> --admiral
formation request carry --from yesterday
formation request pass <request> --recommend b
formation request list --waiting admiral
formation request list --settled-by chief --since 2026-01-01T00:00:00Z --json
formation request show <request>
```

`request list` shortens ASK and LIMIT on a terminal when needed, and on a narrow one [leaves columns out](#tables-on-a-narrow-terminal), starting with OPTIONS, RECOMMEND, GRANT and LIMIT; its piped form remains tab-separated. `request show` uses lowercase labels and prints the full details.

`open` records a one-line ask, a record pointer, and two to four uniquely labeled options.
`--recommend` names one of the labels. `--blocking` records that the asker's work is waiting.
The ID includes the originating room's name. The applied roster supplies the asker's
workspace (`all` for a seat with no workspace) and parent. `--workspace <name>` names the
workspace the request concerns instead: `all`, or a workspace of any seat in the applied
roster, so an advisor or aide with no workspace can ask about one. An unknown name is refused
with `unknown_workspace`, leaving the request and mail unchanged. `--settle` and a later
`settle` check grants against that workspace. The holder and settlement authority are
unchanged. The holder receives one envelope as ordinary room mail. With `--settle <label>`,
the asker instead uses their own effective authority to open and settle in one step.

Who holds an opened request is in the
[request routing table](design/delegated-authority/2_design.md#request-routing-table),
which is checked against the CLI's behavior. A routing refusal (`chief_required`,
`chief_ambiguous`, `request_parent_not_chief` or `request_parent_required`) leaves the
request and mail unchanged; fix the roster and retry. `--settle` needs no holder and is not
routed. Requests opened before this check with no holder stay readable.

`advise` adds a recommendation and explanation without changing the state or holder.
`settle` requires a covering entry for the calling seat, class and request workspace.
`not_authorized` names the seats that hold the class in scope, or its default holder if no
seat holds it. The record preserves the chosen option, settling seat, grant ID and limit at
settlement. A catalog entry has a null grant ID in JSON. The asker receives one envelope.
From a terminal with no agent session and no `--as`, `request settle <request> --option <label>`
records the admiral's answer directly with no grant and no `--source`; `show` names `admiral`
as settler and records that the call came from a terminal (`"terminal": true` in JSON), the
asker receives one terminal-marked envelope, and any pending envelope for the request in the
admiral's mailbox is acknowledged. From a joined seat, `--admiral --source <text>` records
an answer the admiral gave in a chat, naming the entering seat and source, and also
acknowledges the request's envelope in the admiral's mailbox. `reopen` overturns a settlement,
returns the request to the admiral's seat, and mails the asker and the admiral. It also mails
the settling seat if it is neither the asker nor the admiral. From a terminal it needs no `--admiral`; a joined seat must pass `--admiral`. A non-terminal call
with no seat or an unjoined session is refused with `seat_required`, leaving the request and
its mail unchanged. `reopen` changes the record only and does not undo external actions.
Overturned settlements remain visible in `show` and `list --settled-by`.

`carry --from <room>` copies open requests into the current room with their IDs and history. It skips existing IDs and settled requests. Holders missing from the new roster map to its chief, while requests held by `admiral` stay with the admiral and get one envelope in the new room's admiral mailbox, so they appear in both admiral views. Source-room mail is untouched.

`pass` requires the current holder and moves the request as the
[routing table](design/delegated-authority/2_design.md#request-routing-table) shows. A refused
pass leaves the request and mail unchanged. A pass that reaches the admiral stores one envelope in
the admiral's mailbox naming the request. Use
`--recommend <label>` to add advice while passing. `--note` is optional with a recommendation.
Seat-entered request notifications use normal room mail. If a recipient seat has yet to join,
the change is refused and can be retried after it joins. Admiral notifications are stored for
the named seats, including seats that have not joined. Requests waiting on the admiral appear in
both `request list --waiting admiral` and the admiral's `mail inbox`, and settling clears both.

`list` shows all requests newest first by default. Use `--waiting <seat>` for that seat's
open requests or `--waiting admiral` for the admiral's queue. Use `--settled-by <seat>`
for that seat's decisions. `--since` includes activity at or after an RFC 3339 timestamp.
With `--settled-by`, it compares the settlement time. `show` includes the original ask,
options and recommendation, the advice history, and any settlement.

### Viewing a roster

Run `formation roster show [<room>] [--json]` to compare planned seats with joined
seats. Without a room it uses the calling session's joined room. The tree shows
reporting lines, rank, workspace, optional model, effort and record, and live
presence and undelivered mail. Unjoined planned seats and joined seats absent
from the roster are identified. The command does not renew presence. A room
without an applied roster lists its joined seats under SEAT, PRESENCE and UNREAD. Human roster views use short UTC times and print the same uncut table through a pipe. Version 2 roster seats may
include the optional string fields `model`, `effort` and `record`.

Run `formation roster list [--status active|closed] [--json]` to see rooms under
the Formation home, newest first. The opening time comes from the roster
application or the first recorded join. Rooms with neither timestamp appear
last. The list reports held planned seats over the planned count, or the
joined count when there is no roster. It also shows roster workspaces and the
latest presence across all joined seats. The command leaves the home
untouched and reports each unreadable room on stderr.

Run `formation roster close [--room <room>] [--json]` from a joined session to
record its seat and the time of closure. The first close is reported on
subsequent calls. A closed room shows each seat's last presence, and
`roster apply` returns `room_closed`. Mail and watches continue to work. Room
paths outside the home work with `show` and `close`.

`formation mail send <seat> --id <id> --body <body> --re <receipt>` links a reply to an envelope you sent or received. The admiral can answer any receipt in the room. An unknown or inaccessible receipt returns `invalid_reply_receipt`. Retry with the same ID, recipient, body and reply receipt to receive the original receipt. Changing any of those send values under the same ID returns `message_conflict`. The receiving hook names the reply receipt or the request that produced the envelope.

`formation mail log` reads room mail newest first, up to 50 envelopes by default. Each envelope is one row with the columns `RECEIPT`, `TIME`, `FROM`, `TO`, `STATE`, `RE` and `FIRST LINE`. `RECEIPT` is the value `mail show` takes. `TIME` is the short UTC time: `HH:MM` for today, `MM-DD HH:MM` for an earlier day this year and `YYYY-MM-DD` before that. `FROM` shows `watch <name>` for mail a watch produced. The `RE` column shows the answered receipt or the request ID, and `-` for neither. On a terminal, `RE` is left out when no listed envelope is a reply or answers a request, and a [narrow terminal](#tables-on-a-narrow-terminal) leaves out `RE` and then `STATE` (only `STATE` with `--threads`); `mail show` prints both. The sender's ID is in `mail show` and `--json`. On a terminal, `FIRST LINE` takes the width the other columns leave and is cut with one `…`. With no known width, such as `FORMATION_FORMAT=human` through a pipe, nothing is cut. Use `--threads` for one row per thread with the columns `RECEIPT` (the first visible envelope's receipt, which `mail show` takes), `TIME` and `STATE` of the latest visible envelope, `SEATS` (participating seats), `COUNT` (the envelope count) and `FIRST LINE` (the first visible envelope's first line). On a terminal, or with `FORMATION_FORMAT=human`, `--threads` prints that table. An empty result writes `No matching mail threads in this room.` to stderr and exits 0. In automatic piped mode, stdout is empty for that result; a nonempty result prints the threads JSON document. `--json` or `FORMATION_FORMAT=json` prints the JSON document even when no thread matches: `threads`, `total` (the matching thread count) and `truncated` (true when `threads` holds fewer than `total`). Each thread has `latest` (the RFC 3339 storage time of its latest envelope, or null), `seats`, `count`, `state` (the latest envelope's state), `first_line` and `messages`: only envelopes visible to the caller and matching the envelope filters, in receipt order, in the envelope form `mail show` prints (`receipt`, `id`, `sender`, `recipient`, `body`, `sent`, `state`, `reply_to` and `request_id`, among others). `--full` changes nothing in that document, since each message already carries its body. To read the table through a pipe, set `FORMATION_FORMAT=human`; with no known width it is printed uncut. Replies and notifications for the same request group by their explicit links. Each envelope with no links is its own thread. Thread membership comes from those links among all room envelopes, before any filter applies. `--seat`, `--with`, `--since` (RFC 3339) and `--no-watch`, and the caller's visibility, then select which envelopes get a row, message and summary field. A link through an envelope that a filter or visibility omits still joins the selected envelopes on either side of it, and the omitted envelope adds no row, message, seat, count, state, latest time or first line. The thread summary fields (`latest`, `seats`, `count`, `state` and `first_line`) describe only the selected envelopes. `--limit` caps threads in thread mode and envelopes in flat mode. On a terminal or with `FORMATION_FORMAT=human`, unless `--json` or `FORMATION_FORMAT=json` asks for JSON, flat `--full` prints no table: each envelope is the header line `mail inbox` prints, newest first, with its complete body under it, indented and wrapped at word boundaries to the terminal's width, or whole when no width is known. In automatic piped mode, or with `--json` or `FORMATION_FORMAT=json`, flat `--full` changes nothing: the output is the same `messages` JSON document as without it, since each message already carries its body. With `--threads` on a terminal, or with `FORMATION_FORMAT=human`, `--full` still prints each complete body after the table, under its receipt.

`formation mail show <receipt>` prints the complete thread in receipt order, each envelope as the header line and wrapped body described above. The admiral can read the room. A joined seat can show a receipt it sent or received, and the thread includes only envelopes it sent or received. Both commands leave delivery and presence unchanged. In `--json`, log entries carry `reply_to` and `request_id`. Thread mode returns `threads`, `total` and `truncated`. Show returns the requested `message` and the ordered `thread`, including that message.

### Room status

`formation status [--room <room>] [--as <seat>] [--full] [--recent <N>] [--json]` shows the room, seats, your inbox, open requests, watch reader and recent visible mail from one read-only snapshot. `--recent <N>` sets how many of the newest visible messages are listed. It defaults to 5, and `--recent 0` hides recent mail. Each message is one line with its time, sender, recipient, the start of its body and its `#receipt` at the end. A body that does not fit the line, or has a second line, is cut with `…`, and the receipt is kept. `--full` prints complete bodies instead, wrapped under the body column with the receipt on the last line. On a terminal the line width is `COLUMNS` when set, else the terminal's columns. With no known width, such as through a pipe, nothing is cut or wrapped: each first line, or each body with `--full`, prints whole. A terminal caller is the admiral; a joined seat sees its own mail. With no roster, the joined seats are listed. JSON contains the same information for a later pane, and `--recent` limits its `recent` list too. To refresh it in a terminal pane, run `watch -n 5 formation status`.
