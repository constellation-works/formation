# Changelog

## Unreleased

### Added

- `formation init` installs the Formation skill and provider hooks embedded in the binary for
  Claude Code, Codex and Antigravity, and creates the Formation home. Reruns update only what
  it wrote and preserve edits; it never trusts hooks and skips a provider whose Formation
  plugin is installed. `make update-plugins` is unchanged.
- `formation update` installs the newest release (`--version` for an exact one, `--check` to
  report only). It replaces only a published release binary, and only with a download whose
  SHA-256 matches the release's; a local build is reported, not replaced. An npm install is
  upgraded through `npm install -g`. It then reruns `formation init` with the new
  binary for the providers it had installed.
  When it cannot replace the executable, the report's command checks the downloaded asset's
  SHA-256 before installing it and never runs a downloaded script.
- The README setup leads with `npm install -g @orbit-tools/formation` and `formation init`.

## 0.2.0

Fixes from the first full QA sweep, an npm package, and output-mode changes that scripts may
notice. No room or store migration change. Pre-1.0, so the minor bump marks the compatibility
changes listed first.

### Compatibility changes

- Output mode resolves `--json`, then `FORMATION_FORMAT`, then stdout's terminal state. In
  auto mode, `roster` and `grant` refusals, including grants-file refusals during `start`, are
  written as the JSON error document when stdout is piped. On a terminal, a refusal stays on
  one stderr line, even when a room path carries line separators.
- In auto mode, a piped `mail log --threads` writes the JSON document, not the table. When no
  thread matches, it prints the stderr notice, writes nothing to stdout and exits successfully.
  JSON mode, selected by `--json` or `FORMATION_FORMAT=json`, still writes the empty envelope.
- A parentless non-chief seat is refused with `request_parent_required` by `request open`.
  Parentless captain, advisor and aide requests still go to the chief, while a chief's
  parentless request goes to the admiral. Before, a chief's request waited on the admiral
  without mailing it. `request pass` also refuses a parentless non-chief seat, while a
  parentless chief passes to the admiral. `request open --settle` bypasses holder routing and
  settles immediately when the caller has authority for the request. Set `reports_to` in the
  version 2 roster for other parentless seats and retry.
- Carried request mail to the admiral is sent as `admiral`, as every other generated request
  notice is.

### Fixes

- Reopening or carrying a request held by the admiral restores its envelope in the admiral's
  inbox, so the inbox matches `request list`.
- `watch wait` keeps the results of probes that finished when another probe is cancelled at the
  deadline, and a wait that is interrupted consumes no items.
- Unprivileged watches keep working when Orbit reports `delivery_stale_base`.
- `grant load` help and the start reference now say that a nonempty `remove_classes` list is
  refused whole, that a reload replaces the room's house classes, and that omitting a class
  does not end a day grant that names it.
- Usage, mail, authority and role guidance now match the CLI: request routing and the parent
  `request pass` needs, how the admiral finds the active room, refusals for unreadable rooms,
  and which envelopes threaded and flat mail logs show.

### Distribution

- The `@orbit-tools/formation` npm package installs the release binary that matches its version
  and checks its SHA-256. It installs nothing on a mismatch, a missing asset or an unsupported
  platform. See [RELEASING](RELEASING.md#publish-to-npm).

## 0.1.0

First release; no earlier published release is assumed.

- Coordinate version 2 rosters, reporting lines, local seat mail, requests,
  grants and watches in a private SQLite room. Version 1 rosters can be
  checked but cannot be applied. A roster does not grant a host route or wake.
- Install the CLI on macOS and Linux (arm64 or x86_64) with the release's
  version-pinned installer, which checks the binary's SHA-256.
- Install Claude Code and Codex skills and hooks from a checkout, with an
  optional Antigravity plugin. Claude staffing needs desktop session tools.
  Codex idle wake needs a current hook binding and local queue. Antigravity
  idle wake is unavailable, and live hook firing is unverified.
- Human tables use the shared CLI kit, short UTC times and declared optional
  column order. If the table still overflows after optional columns are
  dropped, it can drop further rightmost columns. If the single remaining
  fixed column is still too wide, its cell may be shortened. Stderr names
  omitted columns, and JSON retains all fields. See the
  [leading-cell](docs/design/terminal-output/4_decisions.md#oversized-leading-fixed-cell)
  and [remaining-overflow](docs/design/terminal-output/4_decisions.md#remaining-fixed-column-overflow)
  decisions.
- Room selection uses `--room` or `FORMATION_ROOM`, with `FORMATION_HOME`
  controlling named rooms. Join creates a room; other commands refuse a missing
  room. This preparation makes no room or store migration change. Existing
  pre-release room compatibility remains a separate decision;
  do not assume old binaries can safely use a migrated database concurrently.
- Broader terminal-width discussion is deferred. There is no prior published version against which to claim a breaking-change list.

See [usage](docs/usage.md) for configuration and provider limits.
