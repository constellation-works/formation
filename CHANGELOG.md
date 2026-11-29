# Changelog

## Unreleased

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
