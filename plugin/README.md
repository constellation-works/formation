# Formation plugin

This plugin bundles Formation's skill and hooks for Claude Code, Codex and
Antigravity: a skill that teaches each chat how to run or join a Formation
shift, and provider hooks that hand the chat its Formation mail. Formation lets
several AI sessions on one machine work as one team. One chat leads, each
repository has its own seat, and the seats exchange local mail instead of you
relaying messages between chats by hand.

## Before you install

Install the `formation` CLI and put it on your `PATH`. The plugin on its own
does nothing: every hook command starts with a check for `formation`, and when
the program is missing the hook exits at once and delivers nothing. Mail sent
while it is missing stays stored and arrives at the next hook once `formation`
is back on `PATH`.

```sh
npm install -g @orbit-tools/formation   # or install a release binary
```

Choose a checkout install route:

- **Update every available client:** Run `make update-plugins`. It attempts
  Codex when `codex` is on `PATH` and Claude Code when `claude` is on `PATH`;
  it also attempts Antigravity when `agy` is on `PATH`. At least one of those
  three client commands must be available. To install for only one client, use
  that client's manual command below instead of `make update-plugins`.
- **Install the plugin for one client:** Run only that client's manual steps.
  In Claude Code, add this checkout as the `formation-local` marketplace, then
  run `/plugin install formation@formation-local`. In Codex, run
  `codex plugin marketplace add "$PWD"`, then
  `codex plugin add formation@formation-local`. In Antigravity, run
  `agy plugin install ./plugin`.
- **Standalone `formation init`:** Run `formation init` instead of installing
  the plugin to write the embedded skill and hooks directly into each detected
  client's user configuration.

When `formation init` runs after a plugin install, it skips a provider when it
detects at least one qualifying plugin entry for that provider. It checks
registry/configuration state; it does not inspect the plugin payload or verify
that the client loaded the plugin's hooks and skill. It evaluates entries
individually, so an ignored or disabled entry does not cancel a qualifying
sibling:

- **Codex:** A `[plugins."formation@…"]` table in `$CODEX_HOME/config.toml`
  (default `~/.codex/config.toml`) qualifies when `enabled` is omitted or is
  boolean `true`. A table with `enabled = false` or a non-boolean value does
  not qualify; another qualifying table still makes Codex plugin-managed.
- **Claude Code:** A `formation@…` entry in
  `plugins/installed_plugins.json` qualifies when its array contains a
  `"scope": "user"` record and that ID is not explicitly `false` in
  `settings.json`'s `enabledPlugins`. Explicit `false` disables only that ID.
  Empty arrays, non-array or malformed entries, and `project`/`local`-only
  records do not qualify, but another qualifying user-scope ID still makes
  Claude plugin-managed. In `enabledPlugins`, only boolean `false` disables an
  ID.
- **Antigravity:** The plugin directory counts as a marker only while the
  `init.json` receipt has no Antigravity entry.

See the [scope and enabled-state rules](../docs/usage.md#plugin-package).

When every detected client is plugin-managed, `init` still ensures the Formation
home exists, creates the example `duty.toml` only when the Formation home has no
file there, and creates or updates the Formation-home receipt `init.json`. By
default, those paths are `~/.formation/duty.toml` and `~/.formation/init.json`;
both use `$FORMATION_HOME` when set. The receipt tracks provider files and hook
groups managed by `formation init`; it is preserved when already current. These
two Formation-home files are separate from the provider configuration files where
standalone `init` installs hooks. A refused client, such as a group-writable
`~/.codex`, does not stop the others: when another client can install, `init`
writes the home, `duty.toml` and `init.json`, and reports the refused client as
skipped. When a client is refused and no client can install, `init` fails before
it writes any of them, so none of the three is created.

Open a new chat after installing so the hooks load. A chat that is already
open keeps the hooks it started with.

## The two hooks

The Claude hooks live in `hooks/claude.json`. Both run the local command
`formation hook --provider claude --event <event>`. The hook takes the session
ID from the JSON Claude Code sends it on stdin; that ID alone decides which
seat, if any, the chat is bound to. A subagent's hook input carries `agent_id`
instead, and both hooks do nothing for it. A chat that has not joined a group
also gets nothing.

- **`UserPromptSubmit`** runs when you submit a message. It hands over, at
  once and without waiting, any mail stored for this chat's seat, added to
  your turn as context. Each message carries a header line Formation wrote
  naming the sender, and the message text itself is quoted line by line, so
  text a seat wrote can never look like a Formation header. The hook allows
  itself 60 seconds; in practice it answers as soon as the local store does.
- **`Stop`** runs when a turn ends. It waits — for up to 55 minutes
  (`--hold 3300`, with a 60-minute host timeout) — for mail to arrive for this
  seat. If mail arrives during the wait, the hook puts it on stderr and exits
  with code 2, which wakes the session: Claude Code starts a new turn carrying
  the mail, even though you typed nothing. Only one waiting hook per seat
  delivers, so a second `Stop` hook for the same seat stays silent. When the
  55 minutes run out the hook ends quietly, and later mail waits for your next
  message or for another seat to wake this chat. While it holds, and if no
  reader is already running, the waiting hook also reads the group's watches.

This folder also carries the same pair of hooks for the other clients:
`hooks/codex.json` for Codex, whose `Stop` hook checks once and waits for
nothing, and `hooks.json` for Antigravity, whose `PreInvocation` hook injects
waiting mail before a turn and whose synchronous `Stop` hook checks once and
continues the turn when unread mail arrived (with no idle wake).

## What it reads and writes

The hooks read one page of JSON from stdin (at most 1 MiB) to find the
session, then read and write only your local Formation store: the database at
`~/.formation/formation.sqlite3`, or `$FORMATION_HOME/formation.sqlite3` when
you set that variable. That store holds your groups, rosters, seat bindings
and mail.

- Reading: the seat bound to this session, its undelivered mail, its watch
  notices, and whether another hook is already waiting for the seat.
- Writing: a record that each handed-over message was delivered, a note that
  this seat was seen just now, and — while a `Stop` hook holds — the single
  waiter lease it renews until it delivers or the wait ends.

A hook never creates the Formation home or its database and never binds a
session to a seat; joining a group does that. The hooks write nothing into
this plugin folder. The skill, under `skills/formation/`, is read by the
model as instructions; apart from the entries Claude Code itself keeps, it
writes nothing on its own.

## Does it send anything off the machine?

The hooks send nothing off the machine. `formation hook` is a local program
reading a local database, and seat mail stays in that database until a hook
hands it to your chat on this machine.

Two things around the plugin do leave the machine, and neither is the hooks
sending your mail. While a `Stop` hook holds, it may run the group's watch
probes (`skills/formation/scripts/attention-read.sh` and `ci-read.sh`) when no
other reader is running; those probes run the local `orbit` and `gh` programs,
which contact Orbit and GitHub as any use of those programs does. And using
the skill at all means your chat is a Claude Code session, so your prompts go
to Claude Code exactly as they would without this plugin.

## Remove it

Remove the plugin with the same program that installed it:

```sh
claude plugin uninstall formation@formation-local --scope user
```

If this folder reached Codex or Antigravity instead, use
`codex plugin remove formation@formation-local` or
`agy plugin uninstall formation`. Then restart the client so it reloads its
settings without the hooks.

Removing the plugin stops its skill and hooks in that client. It does not
uninstall the `formation` program, copies that `formation init` installed
outside the plugin system, or your Formation data: `~/.formation` keeps your
groups and mail until you remove it yourself. To remove what `init` installed,
run `formation uninstall` (add `--confirm` to apply) *before* you remove the
`formation` program itself.
