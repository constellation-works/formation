---
type: guide
summary: How to run a first shift, from the setup it needs to the one line you type, what follows, and how to end it.
reader: someone who has installed Formation and has never run a shift
question: how do I run my first shift?
created_date: 2026-12-10
updated_date: 2027-01-02
---

# Your first shift

To run your first shift, install Formation, open a new chat in a supported client and type one line such as `formation orbit defend`; this page explains each step.

**On this page**

- [What a shift is](#what-a-shift-is)
- [Who the seats are](#who-the-seats-are)
- [What must exist first](#what-must-exist-first)
- [The order to type](#the-order-to-type)
- [What happens next](#what-happens-next)
- [The house file](#the-house-file)
- [Where to go next](#where-to-go-next)

## What a shift is

A shift is a period of coordinated work. Several AI sessions, each with a named job, work on one or more repositories while you talk to one of them. Formation records each shift as a **group**. **Orbit** is the task system that holds each repository's backlog.

You do not drive each session yourself. A shift gives you:

| What you get | What it means |
| --- | --- |
| **Work that moves without you** | A session owns each repository and clears whatever stops its work. |
| **News as it happens** | Changes in CI and on the task board reach the sessions as mail. |
| **Only your decisions** | Releases, designs and other choices that are yours come to you with options and a recommendation. |
| **A handoff** | When you end the shift, each repository is left with a written report for the next one. |

## Who the seats are

A **seat** is one named session in the group. Its rank sets its job.

| Rank | What it does | Seat name |
| --- | --- | --- |
| **General** | You. A person, never a session. You give the order and hold the decisions no other seat may take | |
| **Colonel** | The chat you open the shift in. It starts the other seats and is the only one that brings you new decisions | `0-colonel` |
| **Lieutenant** | Owns one repository for the whole shift. You can talk to it in its own chat | `<repo>-lt` |
| **Sergeant** | Does one piece of work at a time for a lieutenant | `<repo>-sgt-1` |
| **Major** | Advises and reviews on one subject. Optional | `0-maj-<subject>` |
| **Captain** | Coordinates several busy repositories. Optional | `<company>-capt` |

A **platoon** is one repository's team. It works in one of two modes:

| Mode | Who works the backlog | Seats at the start |
| --- | --- | --- |
| **Attack** | The sergeants | A lieutenant and one sergeant |
| **Defend** | Orbit's automation. The lieutenant handles what goes wrong | A lieutenant |

For a first shift, pick one repository in defend mode if Orbit already works its backlog, or attack mode if not.

## What must exist first

### Formation installed, with its hooks loaded

A **hook** is a small step the client runs for you. Formation's hooks put new mail into each chat. Install once per machine:

```sh
npm install -g @orbit-tools/formation
formation init
```

`formation init` installs the skill and hooks for each client whose configuration directory exists, and checks whether `formation` is reachable on `PATH`. Then open a **new** chat, because an open chat keeps the hooks it started with. Codex also asks you to trust the hooks once. [Usage](usage.md#plugin-package) lists other ways to install, and what to do when `init` skips a client.

Hooks invoke `formation` by name and exit silently when it is missing. `init` runs a non-executing filtered `PATH` check and warns if no trusted candidate is found, an untrusted `PATH` entry precedes it, or the candidate lives in a shell-only directory (`~/.local/bin`, `~/.cargo/bin`, Homebrew, `nvm` or `fnm`) that macOS desktop apps may not inherit. If you see a warning, clean `PATH` or start the client with that `PATH`.

### A client that can start sessions

| Client | What to know |
| --- | --- |
| **Claude** | Use a Claude desktop Code chat that has the session tools. A headless or terminal session may lack them. |
| **Codex** | Seats can run in desktop chats. A new chat is created only when you ask for one; a headless seat needs your agreement. |
| **Antigravity** | It can hold a seat but cannot wake when idle. It sees mail at its next turn. |

If the colonel cannot open a chat, it gives you the one line to paste into a chat you open yourself. The [Claude](../plugin/skills/formation/references/provider-claude.md), [Codex](../plugin/skills/formation/references/provider-codex.md) and [Antigravity](../plugin/skills/formation/references/provider-antigravity.md) references state each client's limits.

### Orbit set up, with work waiting

- Orbit is installed and your chat can reach it.
- The repository is registered. Run `orbit workspace init` in its directory.
- It has tasks. Check with `orbit task list --status backlog`.

Scribe, a separate tool that records session history, is optional.

## The order to type

Type the order as your first message in the new chat. It is not a terminal command.

```text
formation orbit defend
```

Name each repository and its mode, and separate them with commas. Say it in your own words if you like, and add a client, a model or a major:

```text
formation orbit attack, scribe defend. Orbit on Codex, scribe on Claude, and an architecture major.
```

The repository's name comes from `orbit workspace list`, in the first column. A seat name can hold 1 to 96 ASCII letters (either case), digits, hyphens or underscores, and it cannot be a reserved name such as `general` or `platoon`. A [house file](#the-house-file) can record a short name for a long one.

Later, ask in the colonel's chat for a change: another repository, more help, or a switch of mode.

## What happens next

The colonel reads the last shift's handoff, checks each repository, writes the plan and opens the group. It takes its own seat, starts the others and reports to you.

| What you see | What it means |
| --- | --- |
| **The colonel's report** | Who started, what carried over and what waits for you. |
| **Seat chats** | Desktop seats may have their own chats, titled with the group and seat name when the client supports it. |

### How to check on it

Ask the colonel for "status", or run this in a terminal:

```sh
formation status
```

It shows the seats, open requests, mail and whether the shared watch reader is running.

### How a question reaches you

A seat that needs a decision opens a **request** with two to four options and a recommendation. It goes up through the lieutenant and the colonel, and reaches you only if neither may decide it. The colonel then brings it to you in chat. To see the list yourself:

```sh
formation request list --waiting general
```

### How to answer

Answer in chat, and the colonel records your words as a relayed answer. You can [list and overturn those](usage.md#requests-and-authority). Or do it from a terminal:

```sh
formation request settle <request> --option b --note 'Keep them separate'
```

Give approvals in your own words. By default a lieutenant can ship and land work in its repository. Releases, designs and operator actions stay yours unless you grant them for the day. See [Usage](usage.md#requests-and-authority).

### How to end the shift

Say `formation-complete` in the colonel's chat. In a lieutenant's chat, the same words close only that repository's platoon.

The sessions stop taking new work, stop their watches and write their handoffs. The colonel then checks that no drain still works for the group, records that it checked, and closes it. [Usage](usage.md#closing-a-group) has the details.

## The house file

A **house file** is a document of your own choices, such as which model each rank uses. It is prose, kept in one of your repositories, and grants no authority. Your current words come first, then the house file, then the skill's defaults. A first shift needs none.

The agent guide of the checkout you open the chat in, such as `AGENTS.md` or `CLAUDE.md`, names the file. Each seat reads it as it starts.

A **house catalog** is a different file, which the house file may name. It holds your standing limits and rules as TOML or JSON. The colonel loads it with `formation house load`. It changes only through a diff you approve.

## Where to go next

- [Usage](usage.md): the commands you will type yourself and what to do when one refuses.
- [The Formation skill](../plugin/skills/formation/SKILL.md): how the seats work.
- [Documentation home](README.md): every page by subject.
