<div align="center">
  <img src="assets/logo.svg" alt="Formation logo" width="96" height="96">
  <h1>Formation</h1>
  <p>Coordinate AI coding sessions across workspaces.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.3.0-blue" alt="Version 0.3.0"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <a href="https://github.com/constellation-works/formation/actions/workflows/ci.yml"><img src="https://github.com/constellation-works/formation/actions/workflows/ci.yml/badge.svg?branch=agent-main" alt="CI"></a>
</div>

Formation coordinates AI coding sessions across workspaces. It lets an operator assign roles, exchange messages through a private local inbox and monitor CI or other checks for changes.

**Status:** pre-1.0; commands and provider behavior may change.

## How it works

An operator (the admiral) applies a roster naming a chief and workspace captains. The chief asks a captain to own a workspace, and the captain can assign a CI probe to a sentry. One reader runs the room's watches and mails new results to the assigned seat; a provider hook delivers unread mail on a turn. Requests that need the operator's decision go to the reserved admiral seat. A roster describes reporting lines and intended routes; it grants no host route, idle wake or notification.

## Quick start

**Prerequisites:** macOS or Linux on arm64 or x86_64, Node.js 18 or newer, and Claude Code, Codex or Antigravity.

```sh
npm install -g @orbit-tools/formation
formation init
```

1. The [npm package](npm/README.md) downloads the release binary for your platform and verifies its SHA-256. `formation init` installs the skill and hooks the binary carries for every client it finds ([plugin package](docs/usage.md#plugin-package)).
2. Open a new client chat so its hooks load. Codex asks you to review and trust the new hooks.
3. Verify a roster offline: `formation roster check --json < examples/roster.json` from a checkout prints `{"version":1,"seats":4,"routes":5}`.

Run `formation update` later to install the newest release and refresh the skill and hooks; `formation update --check` only reports.

<details>
<summary>Install without npm</summary>

Choose a tag from the [GitHub releases](https://github.com/constellation-works/formation/releases) and download its `install.sh` asset.

```sh
sh install.sh vX.Y.Z  # Replace vX.Y.Z with the release tag you chose.
formation init
```

The [installer](install.sh) uses `curl` and verifies the binary's SHA-256 before installing it to `~/.local/bin`. Set `FORMATION_INSTALL_DIR` to choose a different directory, and add it to `PATH` if needed.
</details>

<details>
<summary>Build from a checkout</summary>

With Rust 1.89 or newer, Git, Make, `jq`, and both `codex` and `claude` on `PATH`:

```sh
git clone https://github.com/constellation-works/formation.git
cd formation
make update-plugins
```

`make update-plugins` installs the CLI into `~/.cargo/bin`, then adds the skill and hooks as Codex and Claude Code plugins. It needs both executables, so it stops partway, after the CLI install, when either is missing. Antigravity (`agy`) is optional: when `agy` is on `PATH`, the target also installs the Antigravity plugin. Keep the checkout in place and rerun it after pulling.

With only one provider, use this route instead. With Rust 1.89 or newer and Make, run `make install`, keep `~/.cargo/bin` on `PATH`, and run `formation init --provider claude` (or `codex`, or `antigravity`) for the provider you use; repeat `--provider` to add more. Rerun both after pulling.

Roster checks work offline without a provider account, Orbit or a broker.
</details>

## Features

- **Roster and admiral.** A version 2 roster names seats, roles, hosts, workspaces and reporting lines. The operator is the reserved `admiral` seat; no agent joins it, and terminal mail, request and grant calls can use it. A roster check validates its data but does not grant routes or wake access.
- **Seat mail.** Joined seats exchange durable messages in a local SQLite room. Provider hooks deliver unread mail on a turn; envelopes remain available until acknowledged.
- **Provider support.** Claude Code and Codex have prompt and Stop hooks. Claude's Stop hook can wait for mail; Codex can queue an idle-seat wake when a current hook binding and its local queue are available, but a completed child or message alone does not start a new turn. Claude staffing requires a Claude Desktop Code chat that exposes session tools; the plugin alone does not provide desktop session management. Antigravity is a supported roster host with an optional plugin, but live hook firing is unverified and idle wake and blocking-request notifications are unavailable. See the [Claude](plugin/skills/formation/references/provider-claude.md), [Codex](plugin/skills/formation/references/provider-codex.md) and [Antigravity](plugin/skills/formation/references/provider-antigravity.md) guides for details.
- **Watches.** One lease-holding reader runs a room's probes; other readers stand by to take over. New probe results go by seat mail, so delivery follows the recipient host's behavior.
- **Terminal output.** Human views of mail, status, roster, watch, grant and request share a CLI table kit for aligned columns and short UTC times. On terminals, mail bodies wrap and prose cells can be shortened to fit; optional columns and then further rightmost columns may be omitted with a stderr notice; an oversized leading fixed cell may be shortened. JSON preserves the full values, and piped output keeps its documented form.

## Learn more

- [Usage](docs/usage.md): running a shift as the admiral, the commands worth typing yourself and what to do when one refuses.
- [Formation skill](plugin/skills/formation/SKILL.md): how the chief staffs and runs a shift.
- [Terminal output design](docs/design/terminal-output/1_overview.md): shipped terminal behavior and its limits.
- [Feature board](docs/design/FEATURES.md): shipped and in-progress design areas; start with the [Formation overview](docs/design/0-formation/1_overview.md) for roles and authority.
- [Documentation index](docs/INDEX.md): the full document list; [architecture](ARCHITECTURE.md) explains crate boundaries.
- [Changelog](CHANGELOG.md): release history.

## Contributing

Read the [development guide](docs/development.md) for setup and required checks. Changes integrate on `agent-main`.

## License

[MIT](LICENSE).
