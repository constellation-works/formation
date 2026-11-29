# Changelog

## Unreleased

## 0.1.0 (candidate)

First release; no earlier published release is assumed.

- Coordinate version 2 rosters, reporting lines, local seat mail, requests,
  grants and watches in a private SQLite room. Version 1 rosters can be
  checked but cannot be applied. A roster does not grant a host route or wake.
- Install the CLI and Claude Code and Codex skills and hooks from a checkout;
  the optional Antigravity plugin is included. Claude staffing needs desktop
  session tools. Codex idle wake needs a current hook binding and local queue;
  Antigravity live hook firing and idle wake are not verified.
- Human tables use the shared CLI kit, short UTC times and declared optional
  column order. Narrow terminals may omit columns with a stderr notice. When only the leading fixed column remains and exceeds the known terminal
  width, its cell may be shortened;
  Further rightmost columns can also be omitted if the table remains too wide; stderr names omissions and JSON retains all fields. See the [leading-cell](docs/design/terminal-output/4_decisions.md#oversized-leading-fixed-cell) and [remaining-overflow](docs/design/terminal-output/4_decisions.md#remaining-fixed-column-overflow) decisions.
- Room selection uses `--room` or `FORMATION_ROOM`, with `FORMATION_HOME`
  controlling named rooms. Join creates a room; other commands refuse a missing
  room. This preparation makes no room or store migration change. Existing
  pre-release room compatibility remains a separate decision;
  do not assume old binaries can safely use a migrated database concurrently.
- Broader terminal-width discussion is deferred. There is no prior published version against which to claim a breaking-change list.

See [usage](docs/usage.md) for configuration and provider limits.
