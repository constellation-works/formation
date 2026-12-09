<div align="center">
  <img src="assets/logo.svg" alt="Formation logo" width="96" height="96">
  <h1>Formation</h1>
  <p>Coordinate AI coding sessions across workspaces.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.3.0-blue" alt="Version 0.3.0"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <a href="https://github.com/constellation-works/formation/actions/workflows/ci.yml"><img src="https://github.com/constellation-works/formation/actions/workflows/ci.yml/badge.svg?branch=agent-main" alt="CI"></a>
</div>

Formation lets you run a team of AI coding sessions the way you'd run a small crew: you talk to one lead session, and it staffs and directs the rest. The sessions message each other, watch CI for you, and bring you only the decisions that are yours.

**Status:** pre-1.0; commands and provider behavior may change.

## How it works

You open a chat and say `formation solo orbit, solo scribe`. That chat becomes the **chief**. It starts one **captain** per workspace, and each captain works its own backlog. Captains watch CI and the task board, and the new results reach them as mail in their chat. When a captain needs your call, such as releasing or changing a design, it asks the chief, and the request reaches you. You answer in chat, or with `formation request settle` from a terminal. At the end of the day you say `formation-complete`: each captain clears its board and leaves a handoff for the next shift.

## Quick start

**Prerequisites:** macOS or Linux on arm64 or x86_64, Node.js 18 or newer, Claude Code, Codex or Antigravity, and [Orbit](https://github.com/constellation-works/orbit) for task records and the attention board.

```sh
npm install -g @orbit-tools/formation
formation init
```

1. `formation init` installs the skill and hooks in every client it finds ([plugin package](docs/usage.md#plugin-package)).
2. Open a new chat so the hooks load. In Codex, trust the new hooks when asked.
3. Say `formation solo <workspace>`. The chat becomes your chief and starts a captain.
4. Run `formation status` in a terminal to see the seats, your inbox and the open requests.

Later, `formation update` installs the newest release and refreshes the skill and hooks.

<details>
<summary>Install without npm</summary>

Download `install.sh` from a [GitHub release](https://github.com/constellation-works/formation/releases), then:

```sh
sh install.sh vX.Y.Z  # the release tag you chose
formation init
```

The [installer](install.sh) verifies the binary's SHA-256 and installs it to `~/.local/bin`, or `FORMATION_INSTALL_DIR`.
</details>

<details>
<summary>Build from a checkout</summary>

With Rust 1.89 or newer, Git, Make and `jq`:

```sh
git clone https://github.com/constellation-works/formation.git
cd formation
make install && formation init
```

`make update-plugins` installs the CLI and the plugins for Codex and Claude Code together (both must be on `PATH`, and Antigravity's `agy` is optional). Rerun it after pulling.
</details>

## Features

- **One lead, many sessions.** Units run from solo (a captain alone) to squad (a captain, lieutenant, sergeant and sentry) per workspace.
- **Mail between sessions.** A private local mailbox per room, delivered into each chat by hooks. Claude Code wakes on mail while idle only while its Stop hook holds, up to 55 minutes; after that, mail waits for the next prompt or a [manual wake](plugin/skills/formation/references/mail.md#wake-an-unheld-claude-seat). Codex can queue a wake in the tested build.
- **Watches.** CI and board probes run on a timer, and only new results are mailed.
- **Requests and authority.** Each decision has an owner. Releases, designs and operator actions stay yours unless you grant them for the day.
- **Handoffs.** Close-out leaves every workspace with a counted board and a written handoff.

Claude staffing needs a Claude Desktop Code chat that exposes the session tools. Antigravity has no idle wake. See the [provider guides](plugin/skills/formation/references/provider-claude.md).

## Learn more

- [Usage](docs/usage.md): running a shift as the admiral, the commands worth typing yourself and what to do when one refuses.
- [Formation skill](plugin/skills/formation/SKILL.md): how the chief staffs and runs a shift.
- [Formation overview](docs/design/0-formation/1_overview.md): roles, units and authority. The [feature board](docs/design/FEATURES.md) lists the design areas.
- [Documentation index](docs/INDEX.md): every document. [Architecture](ARCHITECTURE.md) covers the crate boundaries.
- [Changelog](CHANGELOG.md): release history.

## Contributing

Read the [development guide](docs/development.md) for setup and required checks. Changes integrate on `agent-main`.

## License

[MIT](LICENSE).
