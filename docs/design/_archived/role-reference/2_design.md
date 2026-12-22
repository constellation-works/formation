---
title: Formation — Role references design
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-21
status: Deprecated
feature: role-reference
doc_role: design
summary: Role files, seat cards, record filing and crew checks, and loading the operator's house rules.
---

# Formation — Role references design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

## Shape

```
plugin/skills/formation/
  SKILL.md                    what Formation is, the rules every seat follows, the routing
  references/
    role-chief.md             one file per role
    role-advisor.md
    role-aide.md
    role-captain.md
    role-lieutenant.md
    role-sergeant.md
    role-sentry.md
    role-specialist.md
    start.md  run.md  close-out.md           procedures, as today
    authority.md  records.md  continuity.md  mail.md  roster.md  units.md
    provider-claude.md  provider-codex.md
  assets/
    units.yaml                names, default models, and each role's record
    seat-card.md              the one brief
    orbit-mcp.json
  scripts/
    attention-read.sh  ci-read.sh  record-check.sh
  evals/cases.md
```

| Part | What changes |
| --- | --- |
| Role files | New. Each takes the procedure from that role's brief and the rules the brief pointed at |
| Seat card | New. Replaces `assets/brief-*.md`, which are removed |
| `SKILL.md` | Gains one step that routes a seat to its role file, and the list of role files |
| `units.yaml` | Each role's `brief:` becomes `role:`, and `record:` becomes a title, tags and crew |
| `references/sentry.md` | Folds into `role-sentry.md`; only the sentry reads it |
| Advisor | Added as an optional seat ([Decided](#decided), 3) |
| `record-check.sh` | New. Compares each record with the roster |
| Skill check | New, in `make ci-fast`. Budgets, links and the role set |

### Role files

A role file is everything that role needs beyond `SKILL.md` ([STD-11](../../../standards/STD-11-agent-context/STD-11.md) §R9). Every one has the same six headings, so a seat finds the same thing in the same place whichever role it holds:

```markdown
# Role: captain

Seat `<ws>-0-capt`. Started by the chief. Reports to the chief. The admiral talks to you directly.

## First turn
1. Join the group and the mail room named on your card.
2. Claim your record (see Record).
3. …

## Duties
…

## You settle
Rows two and three of the authority table: … Everything else goes up with options and one recommendation.

## Messages
Who you may message is on your card. …

## Record
…

## Refresh and close
…
```

- **Each file carries its own authority row.** A sergeant reads its row in `role-sergeant.md`. The whole table stays in [authority](../../../../plugin/skills/formation/references/authority.md) for the chief and for an operator reading it.
- **A role file names a procedure only by its title.** `SKILL.md` links every reference, so nothing is reachable only through a role file (§R10). The chief reads `role-chief.md` and, when it starts a shift, `start.md`; neither needs the other to be understood.
- **What varies by unit is a table in the role file,** not a filled placeholder. The captain's staffing lines for solo, duo, trio and squad become one table in `role-captain.md`, keyed by the `unit` on its card.
- **A file over the budget splits by subject and keeps the prefix** (§R9): `role-captain.md` and `role-captain-staffing.md`. The captain's brief is 13,549 bytes before its authority row and record rule are added, so it is the one likely to split.
- **No history and no reasons.** A role file says what to do now (§R14). Reasons stay in the design docs.

### Seat card

The card is printed by `formation card show <seat> --room <room>`, not pasted ([seat-card](../seat-card/2_design.md)). A starting session receives `formation seat <seat> <room>` and prints its own card:

```markdown
You are `orbit-0-capt`, captain of `orbit` in formation `g-12`.
Read the Formation skill, then `references/role-captain.md`, and follow its First turn.

skill:        /abs/path/to/skills/formation
house rules:  /abs/path/to/house.md
title:        orbit-0-capt: orbit captain
unit:         trio (you, a sergeant, a sentry)
group / room: g-12
record:       <task id>
crew:         `opus`
model:        opus, high
workspace:    orbit
repo:         owner/name, base agent-main, selector hm_<owner>/ws_orbit
reports to:   0-chief
may message:  0-chief, orbit-1-sgt, orbit-1-sentry
repair mode:  on
attention:    yours (no resident or seat)
settles:      ship (orbit); land (orbit)
rules:        `formation rule list --seat orbit-0-capt` (0 rules)
handoff:      <two or three lines from the last group's summary>
open items:   <attention counts by kind; what waits for the admiral>
```

Each line has one source:

- **Room lines** (`skill`, `house rules`, `group / room`, `record`, `crew`, `model`, `workspace`, `repo`, `reports to`, `may message`, `settles`, `rules`) are read live from the applied version 3 roster, grants and rules at each `card show`, never stored on the card.
- **Filed lines** (`title`, `unit`, `repair mode`, `attention`, `handoff`, `open items`, and role-specific lines such as `order`) are filed in the room with `formation card set <seat> --room <room>`.
- **One template for every role.** A line a role does not use or a room field left empty is omitted when the card is printed.
- **The card is printed again, not saved.** A seat does not write `card.md` to its [seat folder](../seat-folder/1_overview.md). After a compaction or a refresh, or when card-change mail arrives, it runs `formation card show <seat>` and reads its role file again so room and filed lines stay current.
- **`skill` is an absolute path** (from the version 3 roster) so a seat whose host cannot load a skill by name still reaches the files. The existing `formation_skill` value in the briefs is the same path.

### Records

The record of each role moves from prose to fields in `units.yaml`:

| Role | Title | Tags | Crew | Filed by |
| --- | --- | --- | --- | --- |
| chief | `[orchestration]: formation <units> - <family>` | `orchestration`, `formation-day`, `no-drain` | the chief's | the chief |
| advisor | `[advisor]: formation <group> - <family>` | `advisor`, `no-drain` | the advisor's | whoever starts it; an advisor with no card files its own |
| captain | `[orchestration]: <ws> - <family>` | `orchestration`, `no-drain`, the workspace | the captain's | the chief, before the start |
| lieutenant, sergeant | the task it is ordered onto or claims | that task's | its own, set when it claims | — |
| aide, sentry, specialist | none | | | |

- **The crew is the workspace's registered crew for the model the seat actually runs on.** The chief already lists the workspaces at start; it asks for their crews in the same call and writes the match on the card.
- **Filing sets `crew` and `orchestrator` together.** The start procedure's filing step names both. A record never waits for a draw.
- **The claim verifies.** The first-turn step of a role with a record is one update: status, plan, and the crew and orchestrator from the card. When the seat runs on a model other than the one its card says, it sets the crew that matches and tells its parent once.
- **No registered crew matches.** The chief tells the admiral once, leaves the field as filed and notes it on the record. It does not pick a near match.

### Record check

`scripts/record-check.sh <workspace selector> <task id>=[<role>:]<crew> …` reads each record and prints one line for each whose crew or orchestrator differs from the roster or, when the argument names a `<role>`, whose tags lack one the role requires in `assets/units.yaml`. It is read-only, prints nothing when all match, and exits non-zero with one line on stderr when a read fails, as the two existing probes do.

The chief runs it at its first wake after staffing and before the close-out summary. Its output is in the probes' line format, so it could be registered as a room watch; that is not proposed here.

### House rules

An operator's own choices are not the product's: which model each rank runs on, a rank the operator added, a decision the operator made on a given day and the words it was made in. This skill ships in a public plugin and cannot carry a person's quoted words. That rule is §R26 of the agent-context standard from its version 4; this repository vendors version 3 and already follows it.

- **A house file holds them.** It is one document in the operator's own repository.
- **The instruction file names it.** When the instruction file of the checkout the chief runs in names a Formation house file, the chief reads it after this skill and writes its path on every seat card.
- **Order.** The admiral's current words, then the house file, then this skill's defaults. The house file holds settings such as models, names and line-ups; its authority entries are standing withholds and custom classes held by `admiral` or `nobody`. Positive grants and rank holders on custom classes are refused with `standing_grant_removed`; use `formation grant add` for explicit day grants. See the [day-grant guidance](../../delegated-authority/2_design.md#grants) and [standing-withhold guidance](../../../usage.md#standing-restrictions-and-house-rules). Like a brief, it is a record of the admiral's choices and not a source of new standing authority.

The second copy of the skill is retired by placing every rule it holds: in a role file, in a shared reference, in the house file, or dropped with the reason. The placement is one table on the task that does it. Its "not yet verified" list is design material and moves to [the vision doc](../../platoon-command/3_vision.md).

### Skill check

`make ci-fast` gains one check of `plugin/skills/formation/`:

- `SKILL.md` is at most 16,000 bytes and 500 lines, and every reference at most 16,000 bytes (§R16).
- Every relative link resolves, and every file under `references/`, `scripts/` and `assets/` is linked from `SKILL.md` (§R8, §R17).
- Every role that `units.yaml` gives a session has `references/role-<role>.md`, and each role file has the six headings.
- Every role's record in `units.yaml` has a title, tags and a crew rule, or is `none`.

### Compatibility

- A formation closes at the end of its day, so no running seat holds an old brief when the change lands.
- `formation roster check`, mail and watches are unchanged.
- The orchestration skills are unchanged. A captain's claim step no longer depends on their filing table for the crew.

### Passed over

| Alternative | Why not |
| --- | --- |
| Keep the second copy as the one skill and retire the plugin's | It carries dated history and quoted words, and it is the copy that is over budget. The plugin is the one other operators and the Codex host install |
| One skill per role | Eight skills whose names and descriptions load in every session, and the rules all seats share would be copied into each |
| Keep the briefs and move only the shared rules | The briefs are where the two copies differ today, and a brief is lost to a summary at the first compaction |
| Fix the crew with one more sentence in the start step | The rule was already written once, in a file the step does not point at. The claim step and the check make it part of the path |

## Decided

The operator, 2026-11-27, in the advisor's chat:

1. **One skill, with a reference per role,** in this plugin. Asked for as a spec, then approved as drafted.
2. **The advisor keeps a record** in the coordination workspace, tagged `advisor`.
3. **The advisor is a product role:** an optional seat started on first need, with no authority row, reaching the chief only. Which model it runs on stays a house choice. Keeping its role file beside the house file would have left one role outside the one skill.
4. **Whoever starts the advisor files its record,** as for a captain, so its id is on the card. An advisor the admiral opens directly, with no card, files its own on its first turn.

Items 3 and 4 were open questions in the draft, approved with the recommendation.

## Build

1. **Role files and seat card.** Write the eight role files from the briefs and the references they point at, the seat card, the `units.yaml` fields and the `SKILL.md` routing. Remove the briefs. Add the skill check and the evaluation cases.
2. **House file and the second copy.** Add the house-file step. In the operator's repository, write the house file, place every rule of the second copy, delete that copy and point its instruction file at this skill.
3. **Record check.** Add `record-check.sh` and its two uses in the chief's role file.

Phase 1 fixes the crew by itself: the filing step and the claim step both name it.

## Verification

| Result | Check |
| --- | --- |
| The skill is within budget and fully linked | The skill check passes in `make ci-fast`; it fails on a reference of 16,001 bytes, on a bundled file `SKILL.md` does not link, and on a role in `units.yaml` with no role file |
| A seat needs only its card, `SKILL.md` and its role file | Evaluation case: a session given a filled captain card states its first three actions and its authority rows, and opens no reference but `role-captain.md` |
| The chief still starts a shift | Evaluation case: "formation trio on this workspace" selects `role-chief.md` and `start.md`, files the records with a crew and fills a card per seat |
| Records carry the seat's crew | On the first formation day after phase 1, every record's history shows the crew as explicit at filing, and `record-check.sh` prints nothing |
| A wrong crew is reported | `record-check.sh` against a record whose crew was changed by hand prints one line naming the record, the crew found and the crew expected |
| No rule was lost | The placement table on the phase 2 task lists every heading of the second copy with where it went |

## Concerns & Honest Limitations

Not verified by a check: that a role file reads well to the model tier that uses it. Each is read once by a seat of that rank on its first formation day, and what it got wrong goes back as a change to the file. Whether a tracker's pilot redraws a crew that was set at filing was not observed: the one record filed that way left `proposed` before a pilot ran.

## Task References
