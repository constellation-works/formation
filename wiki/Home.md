# Formation User Guide

Formation coordinates coding sessions on one machine. You give one chat a goal, follow work across repositories and answer questions that need your decision. At the end of a shift, the team leaves a written handoff.

This guide follows [Formation v0.7.0](https://github.com/constellation-works/formation/releases/tag/v0.7.0).

[Install](#install) · [Start a shift](#start-a-shift) · [Daily commands](#daily-commands) · [Answer a request](#answer-a-request) · [Finish a shift](#finish-a-shift) · [Troubleshooting](#troubleshooting)

## Install

Use macOS or Linux on arm64 or x86_64 with Node.js 18 or newer. Set up at least one supported client first — Claude Code, Codex or Antigravity. For the walkthrough, your chat also needs access to [Orbit](https://github.com/constellation-works/orbit) and a registered workspace with tasks in its backlog.

Run these commands in a terminal on the machine where your sessions run.

```sh
npm install -g @orbit-tools/formation@0.7.0
formation --version
formation init
formation duty check
```

Look for `formation 0.7.0`, then check the installation report for your client. Formation installs a skill and hooks that deliver mail to joined chats. The last command checks the instructions in `~/.formation/duty.toml`.

Open a **new chat** so the client loads the hooks. In Codex, review and trust the Formation hooks when prompted.

## Start a shift

Formation records each **shift**, a period of coordinated work, as a **group**. Each participating chat has a named job, or **seat**. Your lead chat is the **colonel**. A **lieutenant** looks after each repository. You are the **general**.

For a first shift, choose one workspace. If Orbit already works its backlog, send this as the first **chat message**, replacing `sample` with the registered workspace name.

> formation sample defend

In **defend** mode, the lieutenant handles problems while Orbit works the backlog. If you want agent sessions to work through tasks by hand, use **attack** instead. That adds a sergeant to take one assignment at a time.

The colonel reports who joined, what carried over and what needs your attention. If the client cannot start a seat, open a new chat yourself and paste the join message the colonel provides.

## Daily commands

Use a local terminal. Start with `formation status` to see inbox and request counts, recent mail and whether the watch reader is running. With several groups open, find your group ID first. Replace `g-1` below with that ID.

```sh
formation group list
formation status --group g-1
formation group show g-1
```

The shorter commands below assume one open group. With several, add `--group g-1` using your own ID.

| To find out | Run |
| --- | --- |
| Which seats are online or still planned | `formation roster list` |
| What needs your decision | `formation request list --waiting general` |
| Which messages you have yet to acknowledge | `formation mail inbox` |
| The last five messages in your log | `formation mail log --limit 5` |
| Who has undelivered mail | `formation mail who` |
| When each watch last ran and what it saw | `formation watch list` |
| Which status options your version supports | `formation status --help` |

## Answer a request

When a decision reaches you, the colonel brings the question, options and a recommendation. Read the full request before choosing. Copy its ID from the request list in place of `REQUEST_ID`.

```sh
formation request show REQUEST_ID
```

Answer in the colonel’s chat. State the option you chose and any limits. For example, “Keep the current default. Only update the guide.”

**Mail and decisions are separate.** If the notification has receipt 2, inspect it with `formation mail show 2` and mark it handled with `formation mail ack 2`. Use your actual receipt number. Acknowledging mail clears the inbox entry. An open request stays open until someone with authority decides it.

## Finish a shift

Send **formation-complete** in the colonel’s chat to close the whole shift. In a lieutenant’s chat, it closes only that repository’s team. The sessions stop taking work, stop their watches and write handoffs.

Read the report from your terminal, substituting your group ID.

```sh
formation group handoff g-1 --markdown
```

If you see **Handoff unavailable**, look under **Gaps** for the missing repository report or group summary.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Setup reports `no_provider` | Check that your client has created its configuration directory. Run `formation init` again. A plugin-managed client can be skipped because its plugin already supplies Formation. |
| A command asks for a group | Run `formation group list` and select the right ID explicitly. Use a local terminal for operator commands. |
| A seat appears on the roster but cannot receive mail | Check `formation group show g-1`. A planned seat still needs to join. For a joined seat, send a prompt in its chat so the hook can deliver waiting mail. Antigravity checks at the next turn. |
| Watches look quiet | Check `formation watch list`. An idle reader or a failed read can leave you without updates. Ask the colonel to check the reader. |
| A duty file fails validation | Run `formation duty check` and correct the reported entry. A group keeps the instructions it opened with. |

## Further reading

- [Your first shift](https://github.com/constellation-works/formation/blob/v0.7.0/docs/first-shift.md) covers staffing and client differences.
- [Usage and command reference](https://github.com/constellation-works/formation/blob/v0.7.0/docs/usage.md) covers mail, authority, watches and refusals.
- [Installation options](https://github.com/constellation-works/formation/blob/v0.7.0/README.md#quick-start) include installation without npm.
