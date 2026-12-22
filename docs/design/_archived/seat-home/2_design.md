---
title: Formation — Seat home design
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-08
status: Deprecated
feature: seat-home
doc_role: design
type: design
summary: The permit record, the standing launch folder per rank and workspace, the files the operator's apply renders there, the read-only check, and every way a seat's permissions could widen with what stops it.
tags: [seat-home]
paths: ["crates/formation-core/src/app/grant/**"]
related_features: [delegated-authority, rule-catalog, seat-folder, setup, role-reference]
related_artifacts: []
---

# Formation — Seat home design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

The operator approved this design on 2026-12-08. Nothing in it is built. Each section answers one question, gives one recommendation and says what was passed over. It extends the house catalog of the [rule catalog](../../rule-catalog/2_design.md) and the grants of [delegated authority](../../delegated-authority/2_design.md).

Facts about the two providers are from their public documentation, read on 2026-12-08. None was confirmed by a run. Each one the design depends on is listed in [§11 stage 0](#11-build) as something the trial checks.

## 1. The permit

**Recommendation: one catalog, a third kind of record.** A grant says who may decide. A rule says how a seat acts. A **permit** says which commands the host runs for a rank without asking.

| Field | Meaning | Why it is there |
| --- | --- | --- |
| `id` | A short slug, unique in the catalog | The apply output and the check cite it |
| `to` | One or more ranks, or `all` | A home is per rank, so a permit names ranks and never one seat |
| `workspace` | One to 32 workspaces, or `all` (the default) | As for a rule |
| `class` | Optional: the grant class this permit serves | Ties the permission to the authority it exists for (below) |
| `commands` | Command prefixes, each a list of literal words: `["tracker", "task", "approve"]` | One form both providers can match |
| `tools` | MCP tools, each a server name and a tool name | Some granted acts are tool calls, not shell commands |
| `source` | Where and when the operator gave it | The same field a grant and a rule have |

- **A permit follows standing authority.** A permit that names a `class` is rendered for a rank only where the catalog's standing entries give that rank the class in that workspace: the lineup-independent built-in defaults, the house grants and the house withholds in the same file, evaluated from the catalog file alone. `house check` refuses a permit whose class none of its ranks holds anywhere it names (`permit_without_grant`). When withdrawing the final matching standing grant, the operator must remove that permit in the same catalog edit; otherwise check and apply refuse the catalog. If another target still holds the class, the permit may remain and is no longer rendered for the withdrawn target. The operator then previews and confirms apply to remove the obsolete generated permission. Until a valid apply, the old file remains on disk.
- **Only a default that does not depend on the lineup counts.** A built-in default whose holder is fixed by rank (the rank-held defaults, and the sergeant arm of `repair`, which resolves to a sergeant in any lineup) qualifies a permit by itself. A default that the resolver decides from the day's roster does not: the captain arm of `repair`, which holds only in a workspace with no sergeant, is never read as standing authority, because a home is rendered from the catalog file with no room state and one captain home cannot follow both lineups. A permit for the captain's `repair` therefore needs a house grant of `repair` to the captain rank in the catalog. A grant is the same in every lineup, so the permit is rendered whether or not a sergeant is present. Without that grant `house check` refuses the permit (`permit_without_grant`), even though the resolver gives the captain `repair` on a day with no sergeant: the permit follows the standing record, never the day's lineup, and the captain's prompt on such a day is the cost. A house withhold of the class removes the default as before. The rule for any future roster-dependent default is the same: it qualifies nothing until a house grant names the rank.
- **A permit grants nothing.** A command that runs without a prompt is not a decision the seat may make. `request settle` and `grant check` read grants and withholds only, as today.
- **A prefix is narrow.** `house check` refuses a prefix of one word, a prefix whose first word is a shell, an interpreter or a remote runner, a word that is an environment assignment, and any wildcard (`permit_too_broad`). The set of refused first words is a starting list in the code, not a house setting.
- **No class is needed for a seat's own tools.** Reading mail and listing rules serve no decision. Such a permit leaves `class` out and is rendered for every rank it names.

**What a permit cannot cover.** These are limits of the hosts, as documented:

| Case | Why a permit does not reach it |
| --- | --- |
| A command given with an environment assignment in front, such as a tracker's operator override | The host does not match an allow rule past an assignment it does not know. The act needs a flag or a tool on the tracker's side |
| A command run through a remote shell on another host | The prefix is the remote runner, and what follows is one quoted string |
| One use of an MCP tool and not its others | A tool is allowed whole |
| A compound command | Every part must be allowed on its own |

The first two are among the four kinds of refusal observed. Whether the other two were shell commands or tool calls was not read. Stage 0 measures how many of the four a permit removes. A design for the tracker's side, a way to run a granted operator act without the assignment or the remote shell, is filed with the tracker's own project.

**Passed over.**

| Alternative | Why not |
| --- | --- |
| Derive the command list from the grant itself | A class is a kind of decision. Which commands carry it out differs by tracker and by host, and Formation knows neither |
| A hook that approves a tool call by reading the seat's grants at run time | Formation would decide host permissions on every call, from day state a seat can enter for itself. A file the operator read once is easier to inspect than a program's answer |
| One list in the user-level settings | It applies to every session on the host, in or out of a shift, and to every rank alike |
| Prose rules for the host's auto-mode classifier | It is the standing auto-mode rule the operator declined, and a classifier's reading of prose cannot be checked against a grant |

## 2. Standing only

A permit exists only in the house catalog, which the operator approves as a diff.

- **No command adds one.** There is no `permit add`. A direction given mid-shift becomes a permit through a catalog change, as a standing grant does.
- **Day records feed nothing.** `home apply` reads the catalog file and nothing from the room. A day grant, which a seat may enter in the operator's name, can never reach a permission file.
- **A seat asks as today.** A refusal outside the permits is reported once with the command. Whether it becomes a permit is the operator's decision.

## 3. The home

**Recommendation: one standing folder per rank per workspace, outside every repository checkout.**

```text
<homes root>/<workspace>/<rank>/
<homes root>/all/<rank>/          a rank that works across the room
```

The catalog declares which homes exist and which directories each one reaches:

```json
{
  "version": 3,
  "homes": [
    {"workspace": "site", "ranks": ["captain", "sergeant"],
     "dirs": ["<site checkout>", "<worktrees folder>"]},
    {"workspace": "all", "ranks": ["chief", "advisor"], "dirs": ["<umbrella folder>"]}
  ],
  "permits": [
    {"id": "seat-mail", "to": ["all"],
     "commands": [["formation", "mail"], ["formation", "rule", "list"]], "source": "<…>"},
    {"id": "captain-approves", "to": ["captain"], "workspace": ["site"], "class": "operator",
     "commands": [["tracker", "task", "approve"]],
     "tools": [{"server": "tracker", "tool": "task_update"}], "source": "<…>"}
  ],
  "servers": [
    {"name": "tracker", "to": ["captain"], "command": "tracker", "args": ["mcp", "serve"]},
    {"name": "tracker", "to": ["chief"], "command": "tracker",
     "args": ["mcp", "serve", "--operator"], "env_from": ["TRACKER_HOME"]}
  ]
}
```

A version 2 catalog still loads. `homes`, `permits` and `servers` are new in version 3.

- **Why per rank and workspace.** A permit and a rule are scoped by rank and workspace, and those do not change from shift to shift. A seat name does. Two seats of one rank in one workspace share a home.
- **Why a folder.** A desktop session takes its permission file, its MCP file and its instruction file from the folder it is launched in. A session started by another session is given a folder and, as the host's session tool describes itself, no command-line flags, so the folder is the one place per-seat configuration can live.
- **Where.** The default root is `<Formation home>/homes`. `home apply --root <path>` chooses another, and the receipt records it. Apply refuses a root inside a repository work tree (`home_root_in_checkout`): one provider keeps its local permission file at the repository root for a session started in a subdirectory, so homes inside a checkout would share that file again.
- **Reaching the repository.** The home's permission file lists the home's `dirs` as additional directories. A seat reads its checkout there and works in worktrees, as implementers already do.
- **Starting there.** A launch of a seat, by the chief or a captain, starts it with its home as the session folder when the home is `current` (§5 At start). The host may ask the operator to approve a folder the first time, once per home.

**What changes for a seat started in a home.** Documented behavior, unless marked:

| Effect | Consequence |
| --- | --- |
| The checkout's permission and MCP files are not read | Intended. The seat has what its rank was given, wherever it is started |
| The checkout's instruction file is not loaded by itself | The generated instruction file names it (§6) |
| Each home is one project in the provider's app | A seat's sessions from every shift list together. The sidebar gains one entry per home |
| The provider keeps its own memory per launch folder | §7 |
| Skills kept inside a checkout | Not verified whether an added directory supplies them |
| App features tied to the session folder being a repository: the diff view, the pull-request card, worktree isolation | Not verified. Observed once: a seat launched outside the repositories it wrote to opened pull requests in two of them in one shift, and the app listed them without counting the last as the session's own |

**Passed over.**

| Alternative | Why not |
| --- | --- |
| Keep seats in the repository checkout and write its local permission file | Every seat there shares the file, so the list cannot differ by rank. The file would also hold the operator's own entries beside Formation's, with no way to tell them apart |
| A worktree per seat | The tracked permission and MCP files are the same in every worktree, and a worktree of a large repository per seat is heavy |
| A folder per seat name | Seat names change with the day's lineup. The configuration does not |
| Homes inside the plugin's own repository or the room directory | The plugin is shared by every operator. A room lasts a day, and a home must outlast it |

## 4. What Formation writes

Every file below is written only by `home apply`, whole, with owner-only modes and no symlink followed ([STD-05](../../../standards/STD-05-security-boundaries/STD-05.md) R7, R8).

| File in a home | Content | Read by |
| --- | --- | --- |
| `.claude/settings.json` | `permissions.allow` from the home's permits and `permissions.additionalDirectories` from its `dirs`. No other key | Claude Code |
| `.mcp.json` | The home's servers | Claude Code |
| `AGENTS.md` | The generated role instructions (§6) | Both |
| `CLAUDE.md` | One line importing `AGENTS.md` ([STD-11](../../../standards/STD-11-agent-context/STD-11.md) R20) | Claude Code |
| `.codex/rules/formation.rules` | One allow rule per command prefix | Codex |
| `.codex/config.toml` | The home's servers, and no other table | Codex |

Outside the homes it writes one file: the receipt, `<Formation home>/homes.json`, holding the root, the catalog's digest, each written file's digest and when it was applied.

**Formation never writes:**

- the host's local permission file in a home or anywhere else. It belongs to the host app and the operator's own choices there;
- any user-level or managed settings file of either provider, or a provider's record of trusted folders;
- a deny rule, an ask rule, a permission mode, any auto-mode key, a sandbox or approval-policy key, a hook, or an environment block;
- an approval of a project's MCP servers;
- a secret. A server's `env_from` names variables the host passes through. A literal value is refused;
- any file inside a repository checkout;
- anything in a provider's memory or session store.

The operator's request named the local permission file and the Codex configuration file. In a home, Formation writes the folder's shared permission file instead and leaves the local one alone. The whole shared file is then Formation's and can be compared byte for byte, and the local file keeps showing what the operator allowed by hand.

## 5. Apply and check

```sh
formation home apply --catalog <path> [--root <path>] [--confirm]
formation home check [--room <room>] [--catalog <path>] [--seat <seat>] [--json]
```

**`home apply` is the operator's.** He runs it from a terminal after a catalog change, not at every start: nothing a home holds depends on the day.

- It validates the catalog with the refusals of `house check`.
- Without `--confirm` it prints, per home and file, each line it would add and remove, and writes nothing ([STD-01](../../../standards/STD-01-cli-surface/STD-01.md) R5).
- With `--confirm` it writes each file and the receipt. Applying the same catalog again changes nothing and says so.
- A generated file that was changed outside Formation is shown with its foreign lines as removals, and `--confirm` replaces it.
- A permit removed from the catalog leaves the file at the next apply. A home removed from `homes` loses its generated files. The folder and everything else in it stay.
- It refuses to run inside a provider session (`home_apply_in_session`). That is an accident guard, not a boundary ([STD-05](../../../standards/STD-05-security-boundaries/STD-05.md) R5): a session that clears its variables passes it.

**`home check` is read-only and any seat may run it.** It renders the catalog (the one loaded in the room, or a file). For each home it compares the rendering with the files on disk and with the digests the receipt holds for the last apply, and gives one state:

| State | Meaning |
| --- | --- |
| `current` | Every generated file equals the home's rendering. The catalog may have changed since the last apply |
| `stale` | Every generated file equals what the last apply wrote, and the rendering differs from it |
| `drifted` | The files do not all equal the rendering, and do not all equal what the last apply wrote. An absent file equals neither |
| `missing` | The catalog declares no home for that rank and workspace, or the receipt holds none for it |

The states are disjoint, and each home has exactly one. A declared, applied home is `current` if every file equals the rendering, `stale` if every file equals the receipt but the rendering differs, and `drifted` otherwise. So a catalog change that alters no file of this home leaves a `current` home `current`, even when the catalog's digest differs from the receipt's: a permit for another home, or a field no file renders, such as a permit's `source`. The catalog's digest decides no state. `home check` may show whether it changed, as information.

It also lists, per home, the entries in the host's local permission file. Those were added on the host outside the catalog. Each is a candidate for a permit or for removal, and the operator decides.

**At start** the chief runs `home check --room` after `house load` and reads each home's state once, for the start report. Any Formation launch of a seat whose rank is one of a home's `ranks` and whose workspace is the home's (`all` matches every workspace) starts it with the home as its session folder when the home is `current`. That holds whether the chief or a captain launches the seat, as when a captain launches its sergeant. A start-time read can go stale within a shift, so the launching seat runs `home check` for that home just before the launch; `home check` is read-only and any seat may run it. An operator-opened seat, such as `0-chief`, starts in the home its seat card names, by the operator's own choice. Every other launch keeps the folder it has today: a seat whose home is `stale`, `drifted` or `missing`, and a seat with no home. For a seat whose home is not `current`, the chief reports once, with the apply command. The start report gives the time of the last apply from the receipt. The seat card gains a `home:` room line with the path or `none` when this design is built (`home` is already reserved in `card set`).

**At close** nothing is removed. No file in a home came from the day. The chief lists the local entries `home check` found, with the day's grants and rules.

**Passed over.**

| Alternative | Why not |
| --- | --- |
| The chief applies at every start, with the diff shown to the operator | The chief is a seat. A seat that writes permission files widens its own permissions and its units', and a diff shown in a chat is not an approval |
| Apply writes at start whatever the room's grants say | Day grants would become host permissions, and a seat can enter a day grant |
| Apply merges into a file that others also write | Check could no longer compare bytes, and removal would need a record of which lines were Formation's |

## 6. Role instructions

`home apply` renders one `AGENTS.md` per home:

```text
<!-- Generated by `formation home apply` from the house catalog. Do not edit: the next apply replaces it. -->
# <rank>, <workspace>

Standing house rules for this seat. Day rules and changes: `formation rule list --seat <your seat>`.

- `<rule id>`: <the rule's sentence>

Before working in a checkout, read its own instruction file: `<dir>/AGENTS.md`.
```

- **What goes in.** The standing rules that bind the rank in the workspace, as `rule list` resolves them, with each id. For a home under `all`, the rules are grouped by workspace as the list shows them. Nothing else: the role file is the skill's and arrives by the seat card.
- **What stays out.** Day rules, and rules addressed to one seat by name. The file does not carry them, so the seat reads them by `rule list`, at its first turn and after each compaction or refresh (the first-turn step below). A rule of either kind recorded before the seat is staffed produces no change mail, so the list is the only way the seat learns it.
- **Size.** The budget is the aggregate one provider loads from the home ([STD-11](../../../standards/STD-11-agent-context/STD-11.md) R25): the rendered `AGENTS.md` bytes plus that provider's import file bytes (`CLAUDE.md`, and any second-provider import file), including any managed blocks in both. Each provider aggregate is at most 8,000 bytes. Apply refuses a rendering over the budget and names the rank and the provider (`home_instructions_over_budget`). Nothing is cut to fit.
- **Freshness.** A catalog change that alters a file of this home makes it `stale`, and the seat is not started there until the operator applies. A change that alters only another home, or a field no file renders, leaves a `current` home `current` (§5). Within a shift, a changed rule reaches the seat by mail, as for any rule, once change mail for rules is built (rule-catalog §11, stage 2). Until then it reaches the seat by the next `rule list` the seat runs.
- **The first-turn step.** A seat in a `current` home keeps the listing its role file gives it. At its first turn and after every compaction or refresh it runs `formation rule list --seat <seat>`, and its card's `rules:` line keeps that command and the count. The instruction file gives the seat its standing rules; it does not replace the list, which also carries the day rules and the rules naming the seat. Dropping the standing rules from the list needs both prerequisites verified: the instruction file carries every standing rule the list shows, and change mail reaches the seat for each rule that changes. Only then may the list narrow, which is stage 2's work and is not designed here. Until both are verified, the list runs in full.

**Passed over.** Writing the rules into each checkout's instruction file: it is tracked, shared by every seat and by sessions outside any shift, and a rule for captains would be read by all. A managed block inside a hand-written file: the file would have two authors, and the check would compare a part.

## 7. What a home accumulates

**Recommendation: Formation keeps no knowledge in a home.** Its generated files are replaced at each apply, and it adds no notebook.

Knowledge with a subject already has a home, and a second copy would drift from it:

| What a seat learned | Where it goes |
| --- | --- |
| A finding another seat could use | A lesson, in the notes store |
| What it was doing, for its successor | A handoff, in the notes store or on its record |
| A direction of the operator's | A rule or a grant, by the catalog |
| Files it needs between turns today | Its seat folder in the room |

What a home does accumulate is the provider's own, by launch folder: the seat's session history and, where the provider keeps one, its memory. On the host where this was written, one provider keeps a memory folder named for the launch folder's path. A rank in a workspace would then build its own memory with no work by Formation.

- Formation never reads or writes it.
- It exists for one provider, is not reviewed by the operator and is not shared across providers. A memory that matters to another seat belongs in a lesson.
- Moving a seat into a home separates it from whatever memory its old launch folder holds. Whether to carry any of that over is the operator's decision.

**Passed over.** A `notes.md` per home that the seat appends to: a third place for lessons, read by one rank on one host. It returns if seats are seen keeping something that fits none of the rows above.

## 8. How a seat's permissions could widen

Every session on the host runs as the operator, so no file is beyond a session's reach ([STD-05](../../../standards/STD-05-security-boundaries/STD-05.md) R1). The design removes every sanctioned way and makes the remaining one visible.

| Way | What stops or shows it |
| --- | --- |
| A seat enters a day grant for itself | Apply reads the catalog file only (§2) |
| A seat changes the catalog file | No home changes until the operator applies, and apply prints every added line before it writes. The catalog is under version control in his repository |
| A seat loads a changed catalog into the room | Loading writes no file. A home whose rendering changed becomes `stale` and is not used |
| A seat runs `home apply --confirm` | Refused in a provider session, as an accident guard. The role files forbid it, and the receipt records the time of every apply, which the chief's start report shows |
| A seat edits the generated permission file in its home or another's | One provider treats its configuration folder as protected: it prompts, or sends the write to its classifier in auto mode, and allows it only in its bypass mode. The other keeps its configuration folder read-only inside a writable root when sandboxed. `home check` reports `drifted`, and the seat is not started there |
| A seat edits the host's local permission file | The same host protection. `home check` lists every entry there. It cannot tell the operator's click from a seat's edit |
| A seat edits the receipt to match its edit | Check compares with the catalog's rendering, so the home is `stale` at best and is not used |
| A seat edits user-level settings | Outside Formation. The host's protection is the only one, and `home check` does not read those files |

A direct edit cannot be made impossible on a one-user host. It is against the rules that bind every seat, the hosts guard it in their normal modes, and the check finds it for the files Formation renders.

## 9. The 2026-11-23 direction

On 2026-11-23 the operator chose, for a command the host's auto mode refuses, to allow it in that chat or run it himself. He declined a standing auto-mode rule, and the house direction since then is that nobody asks for one and no session edits permission settings.

**What this design reopens.** A command in a permit no longer reaches him. That is a standing permission, which the earlier choice declined. He reopened it himself, on the evidence of the 2026-12-08 shift: the refusals were of acts the seats were already granted, so each one asked him a question he had answered.

**How it differs from what was declined.**

| Declined then | Proposed now |
| --- | --- |
| A prose rule for the auto-mode classifier | Literal command prefixes and tool names. Formation writes no auto-mode key. The provider reads classifier configuration only from user-level, managed and command-line settings, and Formation writes none of those |
| One rule for every session on the host | A list per rank and workspace, in that rank's home |
| A permission with no tie to authority | A permit that names a class is rendered only where standing authority gives the rank that class |

**What stays in force.**

- A refusal outside the permits is reported once, in that session's chat.
- No session edits permission settings. Apply is the operator's.
- A seat does not propose a standing rule. The refusal report names the command, and the operator decides.

The house rule that records the earlier direction is replaced by one in these words when stage 1 lands. That is the operator's catalog change.

## 10. Skill changes

| File | Change |
| --- | --- |
| Authority reference | A permit is named beside a grant and a rule: it lets a command run and decides nothing. A grant still changes no host permission; a permit is the record that does |
| Start | After `house load`, the chief runs `home check --room` for the start report, reporting any non-`current` home once with the apply command. This report is informational, not a launch check. Before each launch, the launching seat checks that home's state again |
| Provider references | Immediately before launching a seat, whichever seat launches it runs `home check` for that home. Use the home as the session folder only when the fresh result is `current`; for `stale`, `drifted` or `missing`, or no home, use the folder used today |
| Seat card | A `home:` room line (already reserved in `card set`). The `rules:` line keeps the list command and count, and from stage 2 also says the standing rules are in the instruction file |
| Role files | The captain checks immediately before each unit launch, including sergeant, sentry and later lieutenant staffing, and uses the same current-home or fallback folder rule. No seat runs `home apply` or edits a file in a home. The first-turn and post-compaction `rule list` step stays until §6's prerequisites are verified |
| Close-out | The chief lists the local entries `home check` found |

## 11. Build

One stage at a time. Each is usable before the next.

| # | Stage | Shows |
| --- | --- | --- |
| 0 | **A trial by hand, no code.** The operator makes one home for one captain and writes its permission file himself from the four refused acts | Which of the four a narrow allow removes in auto mode, and what a session started in a home loads (below) |
| 1 | **Permits and homes for one provider.** Catalog version 3 with `homes` and `permits`, `home apply`, `home check`, the shared permission file, the start step and the card line | Refusals of permitted commands stop reaching the operator |
| 2 | **Instructions.** The generated `AGENTS.md` and its import file | A seat has its standing rules in its instruction file. The list narrows only once the file and change mail for rules are both verified (§6) |
| 3 | **Servers.** `servers` and the MCP file | What a captain can reach no longer depends on where it was started |
| 4 | **The second provider.** Its rules file and its servers, after a trial of its own | The same for a seat on that provider |

**Stage 0 answers these before anything is built:**

- Does an allow rule in a home's shared permission file resolve a command without the classifier in auto mode?
- Does any allow rule match a command with the tracker's override assignment in front?
- Does a session started in a home, with a checkout as an added directory, get that checkout's skills and its MCP servers?
- Where does the host app write an "always allow" choice made in a home?
- Does the host app's session start accept a home as the folder, and what does it ask the operator?
- What do the diff view and the pull-request card show for a session started in a home?
- Does the provider's memory follow the home's path?

If stage 0 shows that the permits remove few of the refusals, the next step is on the tracker's side, a flag or a tool for the granted act, and this design waits for it.

## 12. Verification

| Result | Check |
| --- | --- |
| A permission follows its grant | Start with an applied permit scoped to one class, rank and workspace, with one matching standing grant and a unique generated allow. Remove the grant alone: `house check` and apply refuse `permit_without_grant`, leaving the old file unchanged. Remove the permit in the same catalog edit as the grant: check succeeds, an unconfirmed apply shows the old allow as a removal and writes nothing, and a confirmed apply removes it from the generated file. Also verify that a permit with another matching target may remain while apply removes its allow from the withdrawn target's home |
| A roster-dependent default is not standing | With the built-in catalog, no house grant of `repair` and one permit for the captain rank with class `repair`: `house check` refuses it (`permit_without_grant`) and apply writes nothing, whether the room has a captain alone or a captain and a sergeant. Add a house grant of `repair` to the captain rank: check succeeds and the captain home's generated file holds the permit's allow lines, byte for byte the same when the room has a sergeant and when it has none. Without the house grant, `grant check` shows the captain holding `repair` in the captain-alone room and not in the captain-and-sergeant room; the permit's outcome is the same in both. A permit for the same class with `to` the sergeant rank needs no house grant and renders in both rooms |
| A day grant changes no file | After a seat enters a day grant for a class a permit names, `home apply` on the unchanged catalog reports nothing to change |
| A broad prefix is refused | A catalog with a one-word prefix, or one that begins with a shell, is refused whole by `house check` |
| Nothing is written without the operator | `home apply` without `--confirm` leaves every file and the receipt unchanged. Run inside a provider session it is refused |
| An edit is found | After one line is added to a generated permission file, `home check` reports `drifted` for that home and the start procedure does not use it |
| An edit that changes the tested home's files | After the catalog in the room gains a permit for the tested home's rank and workspace, `home check --room` reports that home `stale` until the operator applies, and no seat is started in it. After apply it reports `current` |
| A home changes after the start report | The chief's start report finds a unit seat's home `current`. Before the captain launches that seat, change the room catalog so its rendering differs from the applied files. The captain's immediate `home check` reports `stale`, and the captain starts the seat in its previous folder, not the stale home. After the operator applies and a fresh check reports `current`, a later launch uses the home |
| An edit affecting another home | With the tested home `current`, the catalog in the room gains a permit for another rank or workspace. The tested home's files are unchanged, so `home check --room` still reports it `current`, not `stale`, and a seat is started in it |
| An unrendered field changes | With the tested home `current`, a permit's `source` changes in the room's catalog. The tested home's files are unchanged, so it still reports `current`, not `stale`, and a seat is started in it |
| Ranks differ | With a server defined twice under one name for two ranks, each rank's MCP file holds its own definition |
| The instruction file fits | A catalog whose rules for one rank render to exactly 8,000 aggregate bytes (`AGENTS.md` plus the provider import file, managed blocks included) applies cleanly for that provider; one more rendered byte (8,001 aggregate bytes) is refused by apply, naming the rank and the provider (`home_instructions_over_budget`) |
| Only allow lines are written | The rendered permission file of every home in the test catalog has the two documented keys and no other |
| A pre-existing named or day rule reaches a newly staffed seat | With a current home for a captain in a workspace, record before the captain is staffed a rule addressed to that captain by its seat name and a day rule for captains in that workspace, so no change mail is sent. The captain's first-turn `rule list --seat <seat>` shows both, and so does the list after a compaction or refresh. The home's instruction file holds neither. A replacement seat for the same rank and workspace shows the day rule at its first turn |
| The listing stays until its prerequisites are verified | Before the instruction file and change mail for rules are both verified, every role file's first-turn and post-compaction step still runs `formation rule list --seat <seat>` in full, and the card's `rules:` line keeps that command and the count |

## 13. Concerns & Honest Limitations

- **Nothing here was run.** Every provider fact is from documentation. Each documentation set disagreed with itself on one point, and long pages were read in part. Stage 0 exists because of this.
- **A permit may remove fewer refusals than hoped.** Two of the four observed kinds are forms the hosts do not match with a narrow rule. The count of refusals in the shift was not taken, so the share a permit removes is unknown.
- **Prefix rules are not a security boundary.** The provider's own documentation says so of its command patterns. A permit lowers the number of prompts. It does not confine a seat.
- **The session-variable guard is weak.** A session can clear its variables and run apply. The design relies on the rule against it, the host's own guard on configuration files, and the receipt's record.
- **Check cannot tell the operator's click from a seat's edit** in the host's local permission file, and it does not read user-level settings at all.
- **A home changes how a seat works.** It is no longer started in its repository. What that does to the host app's repository features is unverified, and the checkout's skills may not load.
- **More folders to trust.** Each home is a project the operator approves once in each provider's app.
- **Two seats of one rank share a home,** and so share the provider's session list and memory there.
- **Absolute paths in the catalog.** `dirs` are host paths. A catalog used on two hosts needs the same layout on both, or a home table per host, which is not designed.
- **The second provider is least known.** Its seats are chats the operator assigns, its rules feature is marked experimental, and how its sandbox treats an added checkout from a home was not established.
- **Change mail for rules is not built.** The rule catalog defers it to its stage 2. Until it exists, a rule changed within a shift reaches a seat at its next list, so the first-turn listing stays (§6).
- **Not read for this design:** the session-start tools of either host app, the hook code, and how the four refused acts were made.

## Task References

No public issue or pull request is cited.
