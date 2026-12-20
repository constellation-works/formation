---
type: guide
summary: How to run a first shift, from the setup it needs to the one line you type, what follows, and how to end it.
reader: someone who has installed Formation and has never run a shift
question: how do I run my first shift?
created_date: 2026-12-10
updated_date: 2026-12-20
---

# Your first shift

To run your first shift, install Formation, open a new chat in a supported client and type one line such as `formation solo orbit`; this page explains each step.

**On this page**

- [What a shift is](#what-a-shift-is)
- [Who the seats are](#who-the-seats-are)
- [What must exist first](#what-must-exist-first)
- [The order to type](#the-order-to-type)
- [What happens next](#what-happens-next)
- [The house file](#the-house-file)
- [Where to go next](#where-to-go-next)

## What a shift is

A shift is a period of coordinated work. Several AI sessions, each with a named job, work through the task backlogs of one or more workspaces while you talk to one of them. A **workspace** is a project that Orbit tracks, with its own list of tasks. **Orbit** is the task system Formation builds on.

You do not drive each session yourself. A shift gives you:

| What you get | What it means |
| --- | --- |
| **Work that moves without you** | A session per workspace clears its backlog and unblocks stalled runs and pull requests. |
| **News as it happens** | Changes in CI and on the task board reach the sessions as mail. |
| **Only your decisions** | Releases, designs and other choices that are yours come to you with options and a recommendation. |
| **A handoff** | When you end the shift, each workspace is left with a counted board and a written note for the next shift. |

## Who the seats are

A **seat** is one named session in the shift. Every seat has a rank that sets its job. The seats are in three groups: you, the two you will talk to most, and the others.

### You, the chief and the captain

| Who | What it does |
| --- | --- |
| **You**, the admiral | You are a person, never a session. You give the order that opens a shift, and you hold the decisions no other seat may take. |
| **The chief** | The chat you open the shift in. It keeps the list of seats, starts the others, advises them and brings you what needs deciding. Its seat name is `0-chief`. |
| **A captain** | Commands one workspace. It owns that workspace's assignment, and its main job is unblocking a stalled run or a red pull request. Its seat name is `<workspace>-0-capt`. You can talk to a captain directly in its own chat. |

### The other seats

The chief or a captain starts these, most of them when the work calls for them. A first shift needs only a captain beside the chief and the aide.

| Seat | What it does | When to want one |
| --- | --- | --- |
| Lieutenant (`<workspace>-1-lt`) | Takes one heavy order at a time in its own copy of the repository, such as a root-cause hunt or a pull request rescue | A piece of work would tie up the captain for a long time |
| Sergeant (`<workspace>-1-sgt`) | Clears routine items and reports to the captain only when it needs a decision | The workspace has steady small items |
| Sentry (`<workspace>-1-sentry`) | Watches CI and the task board and tells the seat above it only what is new | A workspace needs watching but little clearing |
| Advisor (`0-advisor-<n>`) | Advises the chief on design, standards and rules for the shift | You want a second opinion on how the shift itself should work |
| Aide (`0-aide`) | Briefs you, relays your quoted words to the right captain and keeps the Scribe record on instruction | Always: the chief starts one with the shift, so your questions stay off the chief |
| Specialist (`1-spec-<subject>`) | Answers questions on one subject you name. It advises, and settles a request only when a grant covers it | Seats keep asking about one subject that takes a lot of context to load |

### Solo, duo, trio and squad

A **unit** is the line-up of seats for one workspace. Its name says how many seats it has. Every unit has exactly one captain.

| Unit | Seats in the workspace | Pick it when |
| --- | --- | --- |
| Solo | Captain | The workspace is quiet |
| Duo | Captain, sentry | It needs watching but little clearing |
| Trio | Captain, sergeant, sentry | It has steady traffic |
| Squad | Captain, lieutenant, sergeant, sentry | It has the most demanding work |

In a squad the lieutenant starts only when the first heavy order is given. For a first shift, pick solo.

Orbit can keep a standing seat in a workspace, a place for a long-running session that owns the workspace's attention list. While one does, only a solo captain may work there. The chief checks this and tells you.

## What must exist first

Three things must be in place before you type the order.

### Formation installed, with its hooks loaded

A **hook** is a small step the client runs on your behalf. Formation's hooks put new mail into each chat. Install once per machine:

```sh
npm install -g @orbit-tools/formation
formation init
```

`formation init` installs the skill and the hooks for each client whose configuration directory exists. Then open a **new** chat, because an open chat keeps the hooks it started with. Codex also asks you to trust the hooks once. [Usage](usage.md#plugin-package) lists other install routes and what to do when `init` skips a client.

### A client that can start sessions

The chief must be able to start the captains' chats.

| Client | What to know |
| --- | --- |
| **Claude** | Use a Claude Desktop Code chat that exposes the session tools. A plugin install alone does not provide them, and a headless or terminal session may lack them. |
| **Codex** | The chief, aide and captains run in desktop chats you assign. A new chat is created only when you ask for one. |
| **Antigravity** | It can hold a seat, but it cannot wake when idle. A seat there sees mail at its next turn. |

The [Claude](../plugin/skills/formation/references/provider-claude.md), [Codex](../plugin/skills/formation/references/provider-codex.md) and [Antigravity](../plugin/skills/formation/references/provider-antigravity.md) references state each client's limits.

### Orbit set up, with work waiting

The captains read their tasks from Orbit. You need:

- Orbit installed and reachable from your chat, because the chief looks workspaces up through it.
- A workspace registered with Orbit. Run `orbit workspace init` in the project directory.
- Tasks in that workspace's backlog. Check with `orbit task list --status backlog`.

Scribe, a separate tool that records group history, is optional. Without it the shift still runs.

## The order to type

Type the order as your first message in the new chat. It is not a terminal command. This example opens a shift with one solo captain on a workspace called `orbit`:

```text
formation solo orbit
```

Each word means one thing:

| Word | Meaning |
| --- | --- |
| `formation` | Tells the Formation skill that this chat is receiving an order. The chat becomes the chief. |
| `solo` | The unit to staff: one captain, no other seats. |
| `orbit` | The workspace that unit works on. |

To staff several workspaces, separate the pairs with commas: `formation squad orbit, solo scribe`. The word `formation` alone staffs only the chief and the aide. Later in the shift, `formation add duo canon` adds a workspace and `formation trio scribe` resizes an existing unit.

### Where the workspace name comes from

The name comes from Orbit's list of registered workspaces. Run this in a terminal:

```sh
orbit workspace list
```

It prints one row for each workspace. The first column is the name and the second is its id, which starts `ws_`. Use the name, such as `orbit`, not the id.

Seat names use the workspace name, and a seat name may hold only lowercase letters, digits and hyphens, at most 24 characters. A long workspace name can push a seat name past that limit. A house file records an alias for it (see [the house file](#the-house-file)).

## What happens next

The chief prepares before any captain starts. It reads the last shift's handoff, looks up each workspace in Orbit and files a task record for itself and each captain. It then applies a **roster**, the list of seats, starts the captains and reports to you.

### What you see

| What you see | What it means |
| --- | --- |
| **The chief's report** | It says who started, what carried over from the last shift and what awaits you. |
| **New chats** | Each seat has its own chat, titled with its seat name and duty, such as `orbit-0-capt: orbit captain`. |
| **Mail** | Hooks deliver messages between seats. You only receive mail from the chief. |

### How to check on it

Ask the chief for "status", or run this yourself in a terminal:

```sh
formation status
```

It shows the seats, your inbox, open requests and recent mail. It also shows whether the reader is live: a **watch** is a timed CI or board check, and the reader runs them. You can also open a captain's chat and ask it directly. See [Usage](usage.md#room-status) for the rest.

### How a question reaches you

A seat other than the chief reaches you through a **request**: a decision someone needs, with two to four options and a recommendation. The chief brings it to you in chat and it appears in your queue. A blocking request is not pushed to your desktop, so you see it when the chief next speaks or when you list the queue:

```sh
formation request list --waiting admiral
```

### How to answer

Answer in chat, and the chief records your words with their source. Or settle it from a terminal:

```sh
formation request settle <request> --option b --note 'Keep them separate'
```

Your words in chat are what count. A message from a seat is a request, never your approval. A captain can ship and land work, but releases, designs and operator actions stay yours unless you grant them for the day. [Usage](usage.md#requests-and-authority) covers grants.

### How to end the shift

Say `formation-complete` in the chief's chat. Only your own words close a shift. A receiving seat may accept a relay only from its authorized parent, and must verify the relayed source against its assignment; a seat's own message cannot close a shift. In a captain's chat, the same words close only that unit.

On close, the sessions stop taking new work and the watches stop. Each captain clears its board and leaves a handoff. The chief lists the open requests so they can carry into the next shift, and asks which of the day's grants you want to keep. The aide closes separately, on your word.

## The house file

A **house file** is a document of your own choices that the chief reads. It is prose, kept in one of your repositories. It can record, for example, which model each rank should use, the workspace where shift records are filed and the alias for a long workspace name.

It grants no authority. The chief applies choices in this order:

1. Your current words in chat.
2. The house file.
3. The skill's defaults.

### Where it lives and how the chief finds it

The skill fixes no path. The instruction file of the checkout the chief runs in names the house file, and the chief reads that instruction file as it starts. That is the agent guide your client loads for the checkout, such as `AGENTS.md` or `CLAUDE.md`. The chief records its absolute path in the version 3 roster's `house_rules` field. `formation card show` prints `house rules` with that path on each seat card.

### A first shift needs none

If no house file is named, leave `house_rules` out of the roster. The chief then uses the skill's defaults, and `formation card show` omits the `house rules` line from every printed seat card.

Each seat runs the skill's example model and effort for its host, unless your order or a house file names another. On Codex the aide runs Sol at high, as a captain does, so the aide needs no house file to start. Add a house file when you want the same choices to apply to every shift.

### The house file is not the house catalog

The two are easy to confuse. The house catalog is a separate file, which the house file may name.

| | House file | House catalog |
| --- | --- | --- |
| What it holds | Your choices as prose: models, aliases, the coordination workspace | Standing withholds, rules, classes and subjects, as TOML or JSON |
| Who reads it | The chief reads it, then passes its path on | Formation loads it into the room |
| How it is used | Read after the skill, as your choices | `formation house load --room <room> < catalog.json` |
| How it changes | You edit it | Only through a diff you approve, never by a command |

When the house file names a catalog, the chief loads it once the roster is applied. `formation house check < catalog.json` checks a catalog offline. A grant you give for the day with `formation grant add` is separate and ends with the shift.

## Where to go next

- [Usage](usage.md): the commands you will type yourself and what to do when one refuses.
- [The Formation skill](../plugin/skills/formation/SKILL.md): how the chief staffs and runs a shift.
- [Units and ranks](../plugin/skills/formation/references/units.md): the full rules for orders and seat names.
- [Documentation home](README.md): every page by subject.
