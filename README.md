<div align="center">
  <a href="https://github.com/constellation-works/formation"><img src="assets/logo.svg" alt="Formation" width="96" height="96"></a>
  <h1>Formation</h1>
  <p>Coordinate AI coding sessions across providers and workspaces.</p>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-0.8.0-blue" alt="Current version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <a href="https://github.com/constellation-works/formation/actions/workflows/ci.yml"><img src="https://github.com/constellation-works/formation/actions/workflows/ci.yml/badge.svg?branch=agent-main" alt="CI"></a>
</div>

Formation lets you run Claude Code, Codex and Antigravity sessions as one team on the same machine. You assign work and answer questions from one chat, even when each workspace uses a different provider.

**Status:** pre-1.0; commands and provider behavior may change.

## How it works

You open a chat and say `formation orbit attack, scribe defend`. That chat becomes the **colonel**, the lead session you talk to. Each repository has a **lieutenant**, a session that owns it. In attack mode, sergeants work the backlog by hand. In defend mode, Orbit's automation works it and the lieutenant handles what goes wrong. New CI and task-board results arrive by mail.

For example, a Codex colonel uses Formation mail to ask a Claude Code lieutenant about Orbit. Codex sessions can use native messaging within a collaboration tree or an authorized same-host chat route. Claude Code sessions can also message each other directly when the host permits it. If native messaging is unavailable or lacks permission, use Formation mail.

The colonel brings decisions to you, such as releases or design changes. You can answer in chat or use `formation request settle` in a terminal. When you say `formation-complete`, each lieutenant clears its board and leaves a handoff for the next **shift**, a period of coordinated work.

## Quick start

**Prerequisites:** macOS or Linux on arm64 or x86_64, Node.js 18 or newer, Claude Code, Codex or Antigravity, and [Orbit](https://github.com/constellation-works/orbit) for task records and the attention board.

```sh
npm install -g @orbit-tools/formation
formation init
```

1. `formation init` installs the skill and hooks for each client whose configuration directory exists. It skips plugin-managed clients and can refuse unsafe paths or oversized plugin registries. It reports skips and refusals ([plugin package](docs/usage.md#plugin-package)).
2. Open a new chat so the hooks load. In Codex, trust the hooks when asked.
3. Say `formation <repository> defend`. Your chat becomes the colonel and starts a lieutenant.
4. Run `formation status` in a terminal to see the sessions, your inbox and open requests.

Later, `formation update` updates a supported installation and refreshes the skill and hooks. See [updating](docs/usage.md#updating-formation) for its limits.

To [remove Formation](docs/usage.md#removing-formation), preview with `formation uninstall` and run `formation uninstall --confirm` **before** `npm uninstall -g @orbit-tools/formation` or removing the standalone binary. Your groups, mail and duties stay on disk.

<details>
<summary>Install without npm</summary>

Pick a tag from the [releases](https://github.com/constellation-works/formation/releases). With Git and `openssl`, clone the official repository over HTTPS and run the installer from that checkout:

```sh
git clone https://github.com/constellation-works/formation.git &&
cd formation && sh install.sh vX.Y.Z &&  # the release tag you chose
"${FORMATION_INSTALL_DIR:-$HOME/.local/bin}/formation" init  # the binary this install wrote
```

Use the checkout's `install.sh`, not a copy from a release page: the checkout supplies the release key. Before installing to `~/.local/bin` or `FORMATION_INSTALL_DIR`, the installer verifies the checksum manifest's signature, that the manifest names your tag, and the binary's signed SHA-256. Nothing from the release runs before these checks pass. [Installer source](install.sh)
</details>

<details>
<summary>Build from a checkout</summary>

With Rust 1.89 or newer, Git, Make and `jq`:

```sh
git clone https://github.com/constellation-works/formation.git
cd formation
make install && formation init
```

`make update-plugins` installs the CLI and refreshes plugins for each supported client CLI found on `PATH` (`codex`, `claude`, `agy`), honoring `CLAUDE_CONFIG_DIR` and failing only when none is installed. Rerun it after pulling.
</details>

<details>
<summary>Shell completions</summary>

`formation completions bash`, `formation completions zsh` and `formation completions fish` print a completion script for that shell. To load the zsh script, save it as `_formation` in a directory on `fpath`:

```sh
mkdir -p ~/.zfunc
formation completions zsh > ~/.zfunc/_formation
```

Add these two lines to `~/.zshrc` before `compinit` runs, then start a new shell:

```sh
fpath=(~/.zfunc $fpath)
autoload -Uz compinit && compinit
```

If `formation <Tab>` still does not complete, remove the cached `~/.zcompdump` and start a new shell. Bash and fish read their scripts from `~/.local/share/bash-completion/completions/formation` and `~/.config/fish/completions/formation.fish`.
</details>

## Features

- **One lead, many sessions.** Each repository gets a **platoon**: a lieutenant, with sergeants when the work calls for them.
- **Cross-provider mail.** Each participant has a name, called a **seat**, in the shift’s **group**. Formation stores mail locally until a hook delivers it to the recipient’s chat.
- **Watches.** Timed CI and board probes mail only new results.
- **Requests and authority.** Decisions have owners. Releases, designs and operator actions stay yours unless you grant authority for the day.
- **Handoffs.** Close-out leaves each workspace with a counted board and a written handoff.

Claude Code can wake on mail while its Stop hook holds, up to 55 minutes. Later mail waits for the next prompt or a [manual wake](plugin/skills/formation/references/mail.md#wake-a-seat). Codex can queue a wake in the tested build; Antigravity has no idle wake. Claude staffing needs a Claude Desktop Code chat that exposes session tools. See the [provider guide](plugin/skills/formation/references/provider-claude.md).

## Learn more

- [Documentation home](docs/README.md): find a page by subject.
- [Usage](docs/usage.md): run a shift, use commands and resolve refusals.
- [Formation skill](plugin/skills/formation/SKILL.md): how the seats staff and run a shift.
- [Your first shift](docs/first-shift.md): what a shift is, who the seats are and what to type. The [feature board](docs/design/FEATURES.md) lists design areas.
- [Documentation index](docs/INDEX.md): the generated catalogue. [Architecture](ARCHITECTURE.md) covers crate boundaries.
- [Changelog](CHANGELOG.md): release history.

## Contributing

Read the [development guide](docs/development.md) for setup and required checks. Changes integrate on `agent-main`.

The [security policy](SECURITY.md) says how to report a vulnerability and what Formation does not protect.

## License

[MIT](LICENSE).
