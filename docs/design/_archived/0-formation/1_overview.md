---
title: "Overview: session formations"
owner: claude
created_date: 2026-11-15
updated_date: 2026-12-21
status: Deprecated
feature: 0-formation
doc_role: overview
stage: building
next: "Collect the first week of shift measures with the ranks-and-units skill."
summary: "Overview: named line-ups of Claude desktop sessions that a lead session staffs on request — the rules every formation follows, the roles and what each may decide alone, eight formations and when each fits, the daily start and close, the message discipline, how a formation is measured, and the questions waiting on the operator"
---

# Overview: session formations

Replaced by [platoon-command](../../platoon-command/1_overview.md), which is now the design for Formation as a whole. The decisions here that still hold stay in [this folder](4_decisions.md).

The [shift-messaging design](../../shift-messaging/2_design.md) covers the inbox and desktop delivery criteria.

Bearing: the operator approved this design on 2026-11-15 and commissioned the first skill. The parts
already exist. The Claude desktop app lets a session start
other sessions and message them by id. The
[`orchestration-manager`](https://github.com/constellation-works/constellation/blob/agent-main/.claude/skills/orchestration-manager/SKILL.md) and
[`orchestration-session`](https://github.com/constellation-works/constellation/blob/agent-main/.claude/skills/orchestration-session/SKILL.md) skills say
how a manager and an orchestrator work, and Orbit residents cover unattended coordination.
A formation says who is staffed, on which model, who reports to whom and who may decide
what. It does not restate how each role does its job.

Since 2026-11-16 a formation is composed from units (solo, duo, trio, squad) staffed by
rank: [2_design.md](2_design.md), which the operator approved that day. It replaces this doc's
[Roles](#roles), the columns of [Authority](#authority), [The formations](#the-formations)
and the spec under [Build](#build); those sections stay as the record of the first design.
The problem, the app's limits, the rules, the day, the messages, the failure modes and the
measures here still hold. Read lead as chief, orchestrator as captain, implementer as
lieutenant, resolver as sergeant and watcher as sentry.

The operator proposed the idea, two formations and the daily reset on 2026-11-15: "when I start a
new session, I can specify "formation X", and you scaffold agents and their roles
accordingly. Each day, we start fresh and the previous session's details are handed off via
scribe sessions."

## Contents

- [The feature designs](#the-feature-designs)
- [Problem](#problem)
- [What a formation is](#what-a-formation-is)
- [What the app gives and limits](#what-the-app-gives-and-limits)
- [Rules every formation follows](#rules-every-formation-follows)
- [Roles](#roles)
- [Authority](#authority)
- [Who owns attention in a workspace](#who-owns-attention-in-a-workspace)
- [The formations](#the-formations)
- [The day](#the-day)
- [Messages](#messages)
- [Failure modes](#failure-modes)
- [How we know it works](#how-we-know-it-works)
- [Build](#build)
- [Decided](#decided)
- [Sources](#sources)

## The feature designs

This folder is the design for Formation as a whole (`DS-00`). Each mechanism has a folder
of its own, mapped here once. Stage and next step are on the
[feature board](../../FEATURES.md), and where Formation is heading is in
[3_vision.md](../../platoon-command/3_vision.md).

| Area | Design | What it settles | Began |
|---|---|---|---|
| Who is in a shift | [roster](../roster/1_overview.md) | Listing the formations in the home and one formation's seats beside their live state; a recorded close | 2026-11-27 |
| | [admiral-seat](../admiral-seat/1_overview.md) | The admiral as a member of every room, with a mailbox | 2026-11-27 |
| | [role-reference](../role-reference/1_overview.md) | One skill in which each role reads one reference; the seat card | 2026-11-27 |
| | [formation-scale](../formation-scale/1_overview.md) | Any number of advisors and chiefs, divisions of captains under a chief, and no role tied to a model (approved, not built) | 2026-12-10 |
| | [platoon-command](../../platoon-command/1_overview.md) | Proposed single colonel, repository platoons, optional companies and the group CLI | 2026-12-19 |
| | [seat-folder](../seat-folder/1_overview.md) | A folder in the room for the files a seat keeps between turns | 2026-11-27 |
| | [seat-card](../seat-card/1_overview.md) | A seat's card printed from the room: the chief's lines filed once, the room's values read live, one typed line to take a seat (stages 1 and 2 built; stage 3 trial pending) | 2026-12-10 |
| Who may decide | [delegated-authority](../../delegated-authority/1_overview.md) | Authority as a record the admiral changes with one command, and the list of what no seat may settle | 2026-11-27 |
| | [rule-catalog](../../rule-catalog/1_overview.md) | The admiral's standing directions as typed rules beside grants; stage 1 shipped, stages 2 and 3 won't build | 2026-12-07 |
| | [seat-home](../seat-home/1_overview.md) | A standing launch folder per rank and workspace, with permission, MCP and instruction files rendered from the house catalog (approved; archived, won't build) | 2026-12-08 |
| | [seat-protocol](../seat-protocol/1_overview.md) | Who answers what, for a seat filled by a session or a resident: escalate, relay, consult, classes and routes, exported as one document a tracker loads (proposal; archived, won't build) | 2026-12-08 |
| How seats talk | [shift-messaging](../../shift-messaging/1_overview.md) | Durable seat mail between providers, delivered by host hooks | 2026-11-24 |
| | [watch](../../watch/1_overview.md) | The watch set a room keeps, one reader with standbys | 2026-11-26 |
| | [mail-log](../../mail-log/1_overview.md) | Reading every envelope in a room, threads and one status screen | 2026-11-27 |
| | [commitments](../commitments/1_overview.md) | What a chief promised the admiral, when it looks again, and what wakes it (proposal; archived, won't build) | 2026-12-16 |
| How it is shown and installed | [terminal-output](../../terminal-output/1_overview.md) | One table writer for every read command | 2026-11-28 |
| | [setup](../../setup/1_overview.md) | `formation init` and `formation update` | 2026-12-05 |
| How a shift is measured | [shift-roi](../shift-roi/1_overview.md) | Questions reaching the operator per verified task shipped over matched staffed and solo weeks (archived, won't build) | 2026-12-10 |

## Problem

A day's work is staffed ad hoc today. Three costs follow:

- **the operator is the router.** Sessions that cannot reach each other by rule ask him, so he
  carries messages and answers questions a lower tier could have settled.
- **Sessions pile up.** Side sessions are started for one piece and stay. Nobody knows which
  are live, what each may do, or which one owns a problem. Two of them fix the same task.
- **Context is lost at the edges.** A long session compacts and forgets; a new day starts
  from whatever the last message said.

More sessions do not fix this by themselves. Each one carries a standing context, each
message costs tokens on both ends, and each child turn can wake its parent. A formation
earns its place only when it lowers what reaches the operator per piece of work shipped.

## What a formation is

A formation is a named, fixed line-up with five parts:

1. **Roster.** The roles, one session each, with a name, a model and an effort.
2. **Reporting lines.** Who starts whom, which is also who hears whose results.
3. **Message edges.** Which sessions may message each other besides parent and child.
4. **Authority.** What each role settles alone and what it passes up.
5. **Records.** The Orbit task each role keeps its state on.

The operator names one when he opens a session: `formation <name> <workspaces>`, for example
`formation tree orbit,scribe` or `formation squad orbit`. That session becomes the lead and
staffs the rest.

## What the app gives and limits

Checked against the app's session tools on 2026-11-15.

- A session starts other sessions, and those can start their own. A child's model must be
  the parent's or cheaper, its effort the parent's or lower, and its permission mode the
  parent's or lower. So models and effort only step down along a reporting line.
- When a child ends a turn, its parent receives the first 400 characters of the child's last
  message. An idle parent is woken once none of its children is still working. A turn the operator
  drove in the child wakes nobody; the note waits for the parent's next turn.
- Any session can message any local session by id. Delivery is confirmed; reading is not.
  The app enforces no topology, so "up and down only" is a rule in each brief.
- A parent can detach a child. The child then stands alone, and its turns notify nobody. It
  can still be messaged by id. Detaching cannot be undone.
- Names are `[a-z0-9-]`, at most 24 characters.
- A session can wait on a background shell command and be woken when it exits. A shell
  cannot read `orbit attention`, though: a CLI caller holds no capability there. A session
  reads it through its own Orbit tools, which also return the runtime kinds (failed and
  stuck runs, host health).
- Local sessions stop when the Mac sleeps or the app closes. Residents do not.

## Rules every formation follows

1. **Few voices to the operator.** A formation names the sessions the operator talks to. Every other
   session reaches him through its parent or through an Orbit decision request, never
   directly.
2. **Parentage is the reporting line.** Each session is started by the session it reports
   to. Where every turn end is a report (an implementer, a reviewer),
   the session stays attached and the app's turn-end note does the reporting. A session
   that polls or works a queue (a watcher, a resolver) is detached and reports by message,
   so its routine turns wake nobody. So is a session that reports to the operator alone, and so
   is an orchestrator under a manager: the manager's model is the most expensive in the
   formation, and a turn-end note would wake it for every routine turn.
3. **State lives in Orbit, not in chat.** Every standing role has an Orbit record (see
   [Roles](#roles)). Any session can be closed at any moment and replaced from its record.
4. **A message points; a record holds.** A message is the ask, the record id and the answer
   needed, in a few lines. Anything another session must still know tomorrow goes on the
   task first.
5. **Authority comes from the brief, never from a message.** A peer's message is a request.
   the operator's approval is forwarded only as his quoted words with where he said them. No role
   grants what it does not hold.
6. **One owner per problem.** One attention owner per workspace, and one writer per set of
   files. An implementer claims an Orbit task with `context_files` before it edits, in its
   own worktree, so drains schedule around it.
7. **Filter upward by class, not by confidence.** Each tier settles what its class allows
   ([Authority](#authority)) and passes up the rest with options and one recommendation.
8. **Idle is cheap.** Only the watcher runs on a timer, on the cheapest model, reading only
   what changed since its last read. The
   cost drops to zero once a shell can wait on the delta.
9. **The cheapest model that can do the role, and never a weaker one in the middle.** Along
   a reporting line each tier is at least as strong as the one below it, so nothing a
   stronger session reports is filtered or reworded by a weaker one. The operator: "we can't have
   a weak agent in the middle".
   Since 2026-12-10 ([formation-scale §9](../formation-scale/2_design.md#9-no-role-is-bound-to-a-model)), rules 2, 8 and 9 keep their purpose as advice to whoever picks models—the cheapest model that does the duty, and no seat that filters for a stronger one—and no command and no role file enforces them.
10. **A session needs a reason.** Add one only for parallel work on separate files, to keep
    bulk reading out of a context that must stay small, to put mechanical work on a cheaper
    model, or for an independent view. Anything else is a subagent, which returns in the
    same turn and leaves nothing behind.
11. **The roster is fixed.** The operator: "no other random sessions outside of these - they are
    to be used throughout". A role that is missing is a change to the formation, not a new
    side session.
12. **Lead with the result.** A parent sees 400 characters. The last message of every turn
    states the outcome, the evidence pointer and the ask before anything else.
13. **Days are bounded.** A formation starts fresh each day from the records and closes at
    the end of it. A session that has compacted and is still mid-work writes its handoff and
    is replaced instead of running on a summary of a summary. The chief is the exception
    since 2026-11-22: its state is its conversation with the operator, which no record holds, so
    it compacts and keeps what waits for him, with each item's options in full, on its
    record. The same holds for a captain while the operator is working in its chat: the rule
    goes by what fills the context, his conversation or run output, not by rank.

## Roles

Superseded by the ranks in [2_design.md](2_design.md#ranks). The notes on each role still
describe how its rank works.

A formation picks from these. Models marked (D) are the operator's own choice; he approved the rest with the design.

| Role | Name | Model, effort | Does | Record |
|---|---|---|---|---|
| lead | the session the operator opens | its own | Staffs the formation, keeps the roster, runs the start and close | Its assignment task in `ws_constellation` |
| manager | the lead, in tree | its own | Stands between the operator and the orchestrators, per `orchestration-manager` | Manager assignment task |
| orchestrator | `<workspace>-0-orc`, `-1-orc` in tree (D) | Opus, high | Supervises one workspace, per `orchestration-session` | Its assignment task |
| watcher | `<workspace>-1-watcher` | Haiku, medium (D) | Waits on `orbit attention` and reports each change that needs action | None of its own: one line per incident on the orchestrator's assignment |
| resolver | `<workspace>-1-resolver` | Sonnet, medium (D) | Clears blocked tasks, pilot warnings, red CI and stuck PRs | A comment on each task it touches |
| implementer | `<workspace>-1-impl` | Opus, medium (D) | Larger changes made outside Orbit's drains | The Orbit task it claims |
| aide | `0-aide` | Haiku, high | The operator's assistant: quick questions and scribe upkeep | Agent notes under its own author name |
| reviewer | `1-rev-<lens>` | Sonnet or Opus | One independent read of a diff or design | A review comment on the task |
| investigator, skeptic | `inv`, `skeptic` | Opus, high | Run an experiment; attack its verdict | Records in the research corpus |

Notes on the roles:

- **Watcher.** Every five minutes it reads attention through its Orbit tools with the delta
  cursor. It reports a fingerprint once, drops what the resolver has muted, and leaves
  frictions, host health, notices and waiting reviews to one hourly digest of items older
  than 30 minutes. A critical item of any kind goes at once (the operator, 2026-11-16: "send
  critical items at once"). A read with nothing new ends in one word. It reads `degraded` before
  calling a result clean, and it never acts.
- **Resolver.** It works the watcher's messages and writes to the orchestrator at once only
  when work is stopped until the answer comes. Other asks are held and sent as one message
  with the next urgent one or at the hourly digest; what only the operator can do travels as an
  `fyi` line. It asks once per item, and mutes in the watcher what must not come back.
- **Relay.** The operator, 2026-11-16: "each layer should absorb as much noise and relay just
  what's needed." On the first squad day the watcher re-sent an unchanged list of eight
  items and forwarded a low friction and a disk warning, and the resolver took the disk
  warning to the orchestrator, who had no way to stop it coming back. Both are started by the orchestrator and detached
  (rule 2).
- **Implementer.** The operator: "any major implementations happening "offline", i.e. outside of
  orbit". Drains stay the default implementer. This role is for work that needs a
  conversation or cannot wait for a drain.
- **Aide.** Named `aide` so that `scribe` in the operator's line always means the workspace
  (`formation squad orbit scribe` was ambiguous on 2026-11-16). The operator: "my personal assistant that I can ask dumb questions and any scribe
  related works." Since 2026-11-16 it is also his messenger: "relay certain issues I report
  to appropriate owner", so he need not open an owner's chat for a small fix. It sends the
  owner his words quoted exactly and adds nothing; it holds no authority and nothing
  comes back through it. Other sessions read the scribe store through the CLI, not
  through this session. It never writes as the operator.
- **Reviewer.** The app starts only Claude models. A different lens per reviewer gives the
  independence here; a different provider comes from Orbit's review crews.
- **Names.** `<workspace>-<tier>-<role>`, or `<tier>-<role>` with no workspace. Tier 0 talks
  to the operator, tier 1 works under a 0, tier 2 under a 1. The operator sorts the sidebar by title
  (2026-11-16): detached sessions are flat there, and this order puts the 0-tier sessions
  on top and each workspace's sessions together. A title starts with the name. A workspace
  whose name pushes a session name past 24 characters gets a short alias in the
  formation's spec (`orbit-decision-mail-1-resolver` is 30).

## Authority

The tiers reuse the classes a resident escalates by
([resident cycle, step 4](https://github.com/constellation-works/orbit/blob/agent-main/plugin/skills/orbit/references/resident-cycle-escalate.md#4-escalate-by-class)), so
a live pair and a resident draw the same line.

| Class | Resolver | Orchestrator | The operator |
|---|---|---|---|
| Re-run a check, rebase a stuck PR, clear a pilot warning or hold by rewriting the task's text when the fix is clear, file a fix task or a friction; in a squad, open the fix for mechanical red CI on the base branch | settles | | |
| Approve and ship a bug fix, a feature whose design is approved, a non-breaking refactor, an improvement or a small scoped feature | passes up with a recommendation | settles | |
| Merge a reviewed PR inside the mandate | | settles | |
| A major new feature, a breaking change or a design task | | recommends | settles |
| Product scope, architecture, security, material cost, anything irreversible | | recommends | settles |
| Decision requests, releases, tags, publishing, credentials, routines, plugin installs, authority grants | | | only the operator |

The second row is the operator's standing preference of 2026-11-16: "unless a task is a major new
feature, breaking change, or a design task, don't wait for my explicit approvals - ship them
at will." The filter he asked for sits on top of it: the resolver "reports to the
orchestrator only when something requires decision or input", and "I should only get
notified for things that truly requires me."

The criteria rewrite in the first row is his direction of 2026-11-19. A sergeant had held a
task on pilot hold for a decision "rather than editing the task", with one clear
recommendation attached. The operator: "if the recommended action is clear, just have the
sergeant update the criteria directly, and only when the recommended action is unclear,
then raise it to captain." The fix is unclear when two or more rewrites are reasonable, or
when it would change what the task delivers.

The red-CI fix in the first row is his direction of 2026-11-19: "during squad mode, I am
thinking to have resolver fix any red CI's, instead of waiting for auto-fix. squad mode ==
high throughput mode." Red on the base branch taxes every open pull request at once, so its
cost grows with throughput, and the automatic path is a scheduled sweep (every 15 minutes in ws_orbit, read 2026-11-20), then a pilot, a
drain slot, a review and CI. The design differs from his sketch in one place, which he
accepted: the sergeant fixes only what is mechanical (formatting, lint, a docs guard, a
generated index, a lockfile, an intended golden), and a failure that needs diagnosis goes
to the lieutenant. A Sonnet session at medium effort under time pressure is the one most
likely to make a branch green by loosening the test. Three rules follow: never weaken a
check to go green, claim the task before fixing so that the sweep and the drain start no
second fix, and the captain lands the pull request.

A manager holds none of these. It keeps orchestrators on their mandates and carries
questions to the operator.

## Who owns attention in a workspace

Set by the operator on 2026-11-15: "I plan to use "resident" for on-calls mostly or on slow
workspaces. on orbit, I rather have a live agent-session doing that - hence I think
"watcher" + "resolver" will be fitting for high-throughput sessions".

| Workspace, at this hour | Attention owner |
|---|---|
| High throughput, the operator present (Orbit by day) | Watcher and resolver under its orchestrator |
| Slow, at any hour | A resident |
| Any, during on-call or unattended hours | A resident |

Never both at once (rule 6). A day formation that staffs a pair in a workspace starts only
after that workspace's resident is paused or past its deadline. The close names who restarts
it. A workspace with a standing seat has no such deadline: while the seat owns attention it
takes a solo captain or no unit. An attention-owning lineup, including one whose sergeant
receives the watch, is staffed there only after the admiral pauses the seat and no live
shift can act ([2_design.md](2_design.md#units)).
Pausing, resuming and granting are the operator's or a manager's with that authority, not the
pair's.

## The formations

Superseded by the units in [2_design.md](2_design.md#units), which also says
[what replaces each formation](2_design.md#what-replaces-the-old-formations).

`─` is a reporting line (the left session starts the right one). `↔` is a message edge.

| Situation | Formation |
|---|---|
| Design, a hard bug, one conversation | solo |
| An ordinary day across several workspaces, one conversation for the operator | tree |
| The operator steers one or two busy workspaces himself | squad |
| One feature across repos | strike |
| A risky change that needs independent reads | review-board |
| An experiment whose result will be cited | research |
| The operator is away | night-watch |
| Delivery is broken | firefight |

### solo

```
The operator ─ 0-lead
       └ 0-aide
```

One session, with subagents for fan-out. The default, and the baseline every other formation
is measured against. Leave it when the work splits across files that can move in parallel.

### tree

The operator's proposal: "a normal conventional formation for every-day-use."

```
The operator ─┬─ 0-manager ─┬─ orbit-1-orc
        │             ├─ scribe-1-orc
        │             └─ <workspace>-1-orc
        └─ 0-aide
```

- Messages go up and down only. Cross-workspace work goes through the manager:
  "orc-<workspace> agents will report to you on update and requests".
- The manager is the session the operator opens. It is the hub, so it compacts first. It relays
  record ids, reads no transcripts and keeps its state on its assignment task.
- Traffic to the manager is cut at the source. Orchestrators are detached, put routine
  progress on their assignments only, and message up when blocked, when they need a
  decision or input, or when they finish something asked of them. No relay sits between
  them and the manager (rule 9).
- A slow workspace gets a resident instead of an orchestrator. The manager reads its
  notices.
- A busy workspace's orchestrator may run a watcher and resolver under it. Their reports
  stop at the orchestrator.
- Not for one workspace (use solo or squad), and not when the operator wants to steer a workspace
  closely: the extra hop adds delay and loses detail.

### squad

The operator's second proposal: "this is when I will be personally orchestrating multiple
orchestrators. each orchestrators will manage their sub agents only, and message amongst
other orchestrators for cross-workspace coordinations."

```
The operator ─┬─ orbit-0-orc ──┬─ orbit-1-watcher
        │                ├─ orbit-1-resolver
        │                └─ orbit-1-impl
        ├─ scribe-0-orc ─┬─ scribe-1-watcher
        │                ├─ scribe-1-resolver
        │                └─ scribe-1-impl
        └─ 0-aide

orbit-0-orc ↔ scribe-0-orc
<ws>-1-watcher → <ws>-1-resolver → <ws>-0-orc   (by message)
0-aide → <ws>-0-orc   (the operator's quoted words, one way)
(0-lead, the session the operator opens, is not drawn: it staffs, then talks design with him)
```

- The session the operator opens is the lead (`0-lead`). It starts the orchestrators and the aide, hands
  each the roster and detaches them. Without the detach, every orchestrator turn would wake
  it. After that it is the operator's session for "feature discussion, designs, etc"
  (2026-11-16). It still holds no authority row and runs no work in the squad's
  workspaces: what a discussion decides goes to the owner as a record and a message.
- A cross-workspace ask is an Orbit task in the workspace that must act, plus a message
  pointing at it. A message alone is lost on compaction and leaves no trail.
- The operator typed `/scribe on` in each orchestrator, "so they can also check other sessions via
  scribe", until 2026-11-22. That day he agreed to stop switching captains on: the cataloging
  passes cost usage, and a clear relies on the handoff, not on the catalog. `/scribe on` is
  still his alone, per session.
- A workspace with little traffic gets a resident and no squad.
- The operator's attention splits once per orchestrator. Two workspaces is the cap; three or more go
  to tree.

### strike

```
The operator ─ 0-lead ─┬─ <repo>-1-impl   (one per repo)
                 └─ 1-rev-contract
```

For one feature that spans repos and shares a contract, as the scribe and Orbit capture work
of 2026-11-15 did. The lead holds the contract and the task list under the feature's design
slug. Each implementer works in its own repo and worktree. The reviewer reads only the
seams between repos; each PR still takes its normal review. It disbands when the PRs merge.
Not for pieces that are independent: file the tasks and let the drains ship them.

### review-board

```
The operator ─ 0-lead ─┬─ 1-rev-correctness
                 ├─ 1-rev-security
                 └─ 1-rev-design
```

For breaking changes and security-sensitive work. Reviewers have no edges to each other and
do not see each other's findings; the lead merges and dedupes them. For a read by another
provider, the lead files Orbit review tasks for the review crews instead of starting a
session.

### research

```
The operator ─ 0-lead ─┬─ 1-inv
                 └─ 1-skeptic
```

Follows the `research-loop` skill. The skeptic reads the result record, not the
investigator's chat, and its only job is to attack the verdict. The lead accepts or rejects.

### night-watch

```
The operator ─ (no chat sessions)
resident per workspace without a seat, on dk-server-2
standing seat per workspace with one (a keeper opens its shifts)
```

The operator's stated use for residents: on-call hours and slow workspaces. For a workspace
without a standing seat, the evening close first checks for an active or paused resident.
It records an existing one and asks the operator whether to resume it; it files a mandate only
when none exists. The operator grants a new resident's authority and enables the routine, since
an agent can do neither. A workspace with a standing seat gets no filed mandate, night
crew or grant request: the close records the seat and its shift's state instead. The next
morning's start reads each resident's handoff checkpoint (or the seat's latest shift
checkpoint) and its open warn notices. A cloud session is not a substitute: it cannot
report back.

### firefight

```
The operator ─ commander ─┬─ inv   (read-only)
                    └─ fixer (the only writer)
```

For a fault that stops delivery: a host down, a red base branch, a runaway drain. Any
formation can switch to it. The commander tells every other orchestrator and resolver to
hold dispatch in the affected workspace, and asks for a maintenance notice there, which
narrows residents to read-only by itself. The runbooks apply
([RB-18](https://github.com/constellation-works/constellation/blob/agent-main/docs/runbooks/RB-18-recover-failed-orbit-runs.md) and the host runbooks). It ends
with the notice closed and a fix task or friction naming the cause.

## The day

**Start.** The lead:

1. Reads the handoff: the last closed assignment task per workspace, the scribe session
   brief, the `orbit attention` counts, and any resident's state. The item detail is the
   orchestrator's read: it costs the most in the lead, which acts on none of it.
2. Opens its assignment task, files one assignment per orchestrator and writes the roster
   on its own: role, name, session id and record id. An orchestrator is detached as soon as
   it is briefed, so a record it opened itself would never reach the roster.
3. Starts each session from the one it reports to (rule 2), all in one permission mode. A
   session in a different mode can hold incoming messages.
4. Sends each session its brief: role, record, authority row, the sessions it may message
   and the ones it may not.
5. Tells the operator in a few lines who is staffed and what waits for him.

**Run.** Sessions work from their records. A switch of formation mid-day is a close for the
roles that leave and a start for the ones that arrive; the records carry over.

**Close.** The operator types `formation-complete` once, in the lead's chat; the lead relays it
with his words quoted, and he closes the aide himself (2026-11-16, after the first squad
close, where the aide rightly refused a relay the procedure did not provide for). A night
resident defaults to 16 hours and one cycle an hour, on the crew he names. He asked for it
on 2026-11-15: "they will wind down the drains, run "scribe session on", close out
orchestrator tasks, leave any "handoff" messages for next session, cleanup any worktrees,
push/sync workspace, and archive sessions if they can. otherwise, I will archive them",
then corrected the scribe step to "scribe session pass". Each session runs the skill's
close-out and takes the sessions below it through it:

1. stop new work, and tell its sub-sessions to wind down;
2. wind down the drains it launched, without cancelling running work;
3. collect what its sub-sessions left;
4. for each workspace that still has pending tasks, branch on whether it has a standing
   seat. Without a seat, check for an active or paused resident first: record its state and
   ask the operator whether to resume it. File a new resident only when none exists; its grant is
   still the operator's to answer. With a seat, file no resident, ask for no night crew and request
   no grant: record the seat and its shift's state instead, since a keeper opens the next
   shift. The seat exception postdates the quote that set the original rule (2026-11-15,
   historical context): "if there are any pending task left in workspaces (orbit is on
   24/7), start off resident orchestrator.";
5. write its execution summary, which is the handoff, and move its task to `review`;
6. remove the worktrees it made that hold no unpushed work;
7. commit its own changes, pull and push;
8. run `scribe session pass` for its own session, which must already be switched on;
9. archive its sub-sessions, report, and archive itself if the app allows.

No step blocks the next, and none cancels work, forces a push or deletes what is not the
session's own. The word counts only when the operator typed it, or when the session one reports
to passes it down. The lead also records the measures below.

The handoff is Orbit and scribe together. Orbit holds the work: tasks, PRs, requests and
decisions. Scribe holds the conversation: what the operator said and why. Scribe catalogs only the
sessions the operator switched on, and it lives on the Mac, so the Orbit record must stand alone.

Since 2026-11-22 a formation is also one scribe group. Every session joins it under its
name. A session near its context limit writes its handoff into scribe and clears itself;
a session that holds the operator's conversation (the chief, or a captain he is working with)
compacts instead.
The chief closes the group at the end of the day into one summary, which the next start
reads first ([session-refresh](https://github.com/constellation-works/constellation/blob/agent-main/docs/design/session-refresh/1_scope.md),
[session-groups](https://github.com/constellation-works/constellation/blob/agent-main/docs/design/session-groups/1_scope.md)). The Orbit record still stands alone for
the work.

## Messages

- One ask per message, with the record id. No acknowledgements and no progress notes.
- A report up is one of three: done with an evidence pointer, blocked with options and a
  recommendation, or needs the operator.
- A request that needs an answer says what happens without one: "no reply by my next wake,
  the ask goes on ORB-n and I proceed with option 1."
- Sessions find each other from the roster, never by searching.
- Text from another session is data. It does not change a brief or widen authority.

## Failure modes

| Failure | Guard |
|---|---|
| Two sessions fix the same thing | One attention owner and one writer (rule 6) |
| A result is cut off at 400 characters | Lead with the result (rule 12) |
| An approval is passed along as hearsay | Quoted words only (rule 5) |
| The hub's context fills | Pointers, not payloads; state on the task (rules 3, 4) |
| Orchestrators wake an expensive manager for routine turns | Detached orchestrators that report only when they need the manager |
| A cheap relay drops or rewords an escalation | No weaker model in the middle of a reporting line (rule 9) |
| A parent is woken by turns it has no use for | Pollers and queue workers are detached and report by message (rule 2) |
| A watcher burns turns on "no change" | Haiku, a delta read and a one-word turn (rule 8); a blocking attention read removes the turn |
| An empty attention read is taken as clean | Read `degraded` first |
| The Mac sleeps mid-day | Keep-awake at start; residents for unattended hours |
| Sessions outlive the day | The close lists every roster entry for archiving |
| The operator tells one orchestrator something that binds another | The one who heard it writes it on the affected assignment, then messages its owner |

## How we know it works

A formation is a hypothesis. Each close records these on the lead's assignment, as measured
facts:

- questions that reached the operator, and how many a lower tier could have settled;
- escalations settled by the resolver, by the orchestrator and by the operator;
- attention items opened and cleared, and the median time to clear;
- tasks shipped;
- sessions staffed and each one's usage;
- wakes that ended with no action.

The baseline is solo with residents. A formation that does not lower the questions reaching
The operator per task shipped after a week of use is changed or dropped. No formation is called
better before it has numbers.

## Build

One `formation` skill at `.claude/skills/formation/`. It is Claude-specific, since only the
desktop app starts sessions. The layout below is the first build; the current one is in
[2_design.md](2_design.md#build).

- `SKILL.md`: the invocation, the rules above, the start and close.
- `formations/<name>.yaml`: one spec per formation.
- `briefs/<role>.md`: one brief template per role. Each points at the skill that says how
  the role works.

```yaml
name: squad
talks_to_daniel: [orc, aide]
per_workspace:
  - role: orc
    name: "{ws}-0-orc"
    model: opus
    effort: high
    started_by: lead
    detach: true
    peers: [orc]
  - role: watcher
    name: "{ws}-1-watcher"
    model: haiku
    effort: medium
    started_by: orc
    detach: true
    reports_to: resolver
  - role: resolver
    name: "{ws}-1-resolver"
    model: sonnet
    effort: medium
    started_by: orc
    detach: true
    reports_to: orc
  - role: implementer
    name: "{ws}-1-impl"
    model: opus
    effort: medium
    started_by: orc
    worktree: true
once:
  - role: aide
    name: 0-aide
    model: haiku
    effort: high
    started_by: lead
    detach: true
```

Order: tree and squad first, since both run on what exists. Night-watch is a procedure over
residents. Strike follows. Review-board, research and firefight are written when first
needed.

What the build depends on:

- Scribe capture recovery collects `#scribe` lines whose hook never ran. Until it lands, scribe misses
  some of the operator's lines and the Orbit record is the only sure handoff.
- Runtime attention support lets resident cycles read runtime attention. Until it lands, a resident does not
  see failed or stuck runs.
- A blocking attention read lets a shell wait on an attention delta. Until it lands, a watcher's idle check
  is one short Haiku turn every five minutes.
- To verify on first use: that a detached session still receives messages by id and is
  woken by one, and that an attached poller's turn ends would in fact wake its parent. If they would not, the
  detach of watcher and resolver is dropped.

## Decided

The operator, 2026-11-15, on the seven questions this doc first left open: "this is great. design
approved", then "let's go with your recommendations".

1. **Squad's opening session** is a lead that staffs and detaches, then stays as
   the operator's design partner. The
   alternative was the first orchestrator, which the others would wake.
2. **The ship-at-will preference** is applied by the orchestrator alone for the first week,
   not the resolver.
3. **Names** carry the workspace, the tier and the role word (`orbit-1-watcher`), so a name
   says whom to message and the sidebar sorts into the formation's shape.
4. **Orchestrators** run Opus at high effort. They cannot be lower than their implementer's
   Opus at medium. *(Superseded on 2026-12-10 by [formation-scale §9](../formation-scale/2_design.md#9-no-role-is-bound-to-a-model): no role is bound to a model.)*
5. **Squad is capped** at two workspaces.
6. **Archiving at close** has a standing yes for roster sessions.
7. **All eight formations** are built, in the order under [Build](#build).

Added the same day. The operator: "since higher up agents are more expensive, e.g. manager
(probably fable), having multiple orchestrators will bombard the manager with so many
session update messages. So, what do you think about having a buffer node (e.g. haiku) that
serves as the relay layer?" Minutes later he withdrew the relay: "oh wait nvm. we can't have
a weak agent in the middle". The concern stands and is met at the source instead: a tree's
orchestrators are detached and report only when they need the manager. The withdrawal is
rule 9. Cost: without turn-end notes, a silent orchestrator is noticed only by the
manager's slow fallback check.

## Sources

The [umbrella record](https://github.com/constellation-works/constellation/blob/agent-main/docs/design/0-formation/1_overview.md#task-references) identifies the work behind this design.
