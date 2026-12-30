---
title: Formation — Rule catalog design
owner: claude
created_date: 2026-12-07
updated_date: 2026-12-30
last_validated: 2026-12-07
status: Accepted
feature: rule-catalog
doc_role: design
type: design
summary: The rule record, the house catalog it shares with grants, how a seat lists and meets its rules, the overlap check that makes supersession visible, and who may record a rule.
tags: [rule-catalog]
paths: ["crates/formation-core/src/app/grant/**"]
related_features: [delegated-authority, role-reference]
related_artifacts: []
---

# Formation — Rule catalog design

Today `formation house load` replaces the group’s catalog. In the unbuilt [standing-groups design](../standing-groups/2_design.md), a narrower rule would replace a wider rule only by naming it. Otherwise both would apply.

[Overview](1_overview.md) · [Decisions](4_decisions.md) · [House file migration](references/house-migration.md)

The operator approved this design on 2026-12-07. Stage 1 has shipped and ends the build: stages 2 and 3 are won't-build (the operator, 2026-12-19) ([§11](#11-build)). Each section answers one question, gives one recommendation and says what was passed over. The commands and file shapes follow [delegated authority](../delegated-authority/2_design.md), which this design extends and does not replace.

## 1. What a rule is

A rule is a standing direction of the general's on **how a seat acts**. It binds named ranks or seats, in named workspaces, until it is superseded or retired.

A direction lives in one record. Which one is decided by what the direction binds:

| The direction | Its record | Why there |
| --- | --- | --- |
| Says who may decide a kind of question | A grant or a withhold | `request settle` checks it. A rule never permits anything (§7) |
| Says how a rank or a seat acts in a shift | **A rule** | It needs a scope in ranks and workspaces, which only Formation's roster knows |
| Sets a value the skill reads: a model for a rank, an alias, a folder, the coordination workspace | The house file, as prose and tables | A setting has no scope to resolve and nothing to supersede but its own line |
| Says how code or documents are written | A standard, in the project's own standards | It binds every author, in or out of a shift, and review enforces it |
| Is the operator's taste in any session, with or without a shift | A preference, in the notes store | It binds no rank, and the notes store already shows it at every session start |
| Was learned by a seat while working | A lesson, in the notes store | It is an agent's finding, not the general's direction. It becomes a rule only when he says so |
| Binds any session in one repository | That repository's instruction file | It loads with the checkout, shift or not |
| Records the moment something was decided: options, reasons, his words | A decision entry, in the notes store | A rule's `source` points at it. The rule holds the standing consequence |
| Is how Formation itself works for every operator | The skill | It is the product, not a house choice |

- **A rule that a machine could enforce** still starts as a rule. When a gate is built for it (a tracker setting, a host permission, a Formation refusal), the rule names the gate in `enforced_by` and stays as the statement of intent.
- **One operating-rule tag in the notes store goes.** The operator's notes store has an unused tag for agents' operating rules. With this catalog a direction that binds seats is a Formation rule, and that tag would be a second home for it. Retiring the tag is the operator's act in his own store.

**Passed over.** Keeping rules as notes-store entries: the store is optional for Formation, knows no rank or roster, and cannot answer which rules bind a seat. Making every house setting a rule: a model table has nothing to resolve or supersede, and typed settings are a different feature nobody has needed.

## 2. The record

| Field | Meaning | Why it is there |
| --- | --- | --- |
| `id` | A short slug, unique in the catalog: `general-starts-drains` | A relay cites the id instead of restating the rule |
| `rule` | One sentence in the imperative, at most 240 characters, in the catalog's own words | It is what a seat reads. A sentence keeps a seat's list short |
| `to` | One or more ranks or seats, or `all` | A seat is shown only what binds it |
| `workspace` | One to 32 workspaces, or `all` (the default) | The operator may want different rules in different workspaces. The names are the roster's, for rules |
| `about` | One to three subjects from the catalog's list | The overlap check compares rules by subject (§6), and a subject can attach its rules to a class (§5) |
| `source` | Where and when the general gave it | The same field a grant has. In the house catalog it may point at a decision entry that holds his words |
| `supersedes` | Ids of the rules this one replaces | Makes the replacement a recorded fact |
| `instead_of` | Ids of wider rules this one replaces in its own scope only | A workspace's exception to a wider rule. The wider rule stays in force everywhere else |
| `beside` | Ids of same-subject rules that stay in force | Records that the overlap was looked at |
| `enforced_by` | Optional: the gate that already enforces it, in words | Tells a seat that a refusal elsewhere is this rule at work, and marks rules that have become structure |
| `for` | `day` or `standing`, for rules | A direction given mid-shift applies at once; it becomes standing only through the catalog |
| `entered_by`, `entered_at` | The seat or terminal that recorded it, and when | Audit, for rules |

**Left out, and why.**

- **A priority or severity.** Every rule binds. A narrower rule replaces a wider one only when it names it in `instead_of` (§6). Nothing is resolved by specificity alone.
- **`global` as a second word for every workspace.** Grants already say `all`, and so does `to`. One word for one meaning.
- **A rationale or the general's words.** They belong to the decision entry or the house catalog's `source`. The public skill and Formation's output carry neither.
- **Examples and procedure.** A rule that needs steps points at a role file or a runbook.
- **An expiry or review date.** The observed failure is a contradiction nobody saw, which supersession covers. No rule has been seen to go stale without a later direction against it.
- **Enforcement.** Formation records a rule and shows it. It refuses nothing on a rule's account.

## 3. One house catalog

**Recommendation: one file, two kinds of record, one load.** Withholds and rules are the same subject, the general's standing directions, with the same provenance: a source, a lifetime, a group or house origin, mail when they change. They differ in what reads them. `request settle` applies a withhold. Positive grants are day-only. A seat reads a rule.

The grants file becomes the house catalog at version 2. Version 1 and 2 catalogs accept TOML or JSON with the same validation and application semantics. The core uses the Serde-compatible `toml` crate for TOML parsing rather than maintaining a parser; Cargo.lock pins it and the dependency policy checks its licenses, sources and advisories.

```json
{
  "version": 2,
  "classes": [],
  "subjects": [
    {"name": "drain", "covers": "Starting, restarting and winding down a tracker drain"},
    {"name": "refresh", "covers": "Refreshing, compacting and clearing a seat's session"}
  ],
  "grants": [],
  "rules": [
    {"id": "general-starts-drains", "to": ["lieutenant", "colonel"], "about": ["drain"],
     "rule": "The general starts and restarts drains; say once that one is needed, with the command.",
     "source": "<chat and time the general said it>"},
    {"id": "compact-not-clear", "to": ["colonel"], "about": ["refresh"],
     "rule": "Compact your session; never clear it.",
     "source": "<…>", "beside": ["refresh-without-asking"]},
    {"id": "refresh-without-asking", "to": ["colonel"], "about": ["refresh"],
     "rule": "Refresh without asking when the session grows slow.",
     "source": "<…>"},
    {"id": "lieutenant-starts-drains", "to": ["lieutenant"], "workspace": ["site", "docs"], "about": ["drain"],
     "rule": "Start and restart your workspace's drain yourself; tell the colonel when you do.",
     "source": "<…>", "instead_of": ["general-starts-drains"]}
  ]
}
```

- **A rule's `workspace`** is a list of 1 to 32 workspace names, or `all`. Left out, it is `all`. The first three rules above hold in every workspace. The fourth holds in two, where it replaces the first for lieutenants; the colonel and every other lieutenant keep the first. The stage-1 load stores the `instead_of` and `beside` links above; their reference and overlap checks were stage 2 work and won't be built (§11).
- **A subject** has a `name` and `covers`, with an optional `class` planned for stage 3, which won't be built (§11). Naming a class shows the subject's rules wherever that class is listed for a seat (§5). An unknown subject in a rule is refused, so a misspelling fails instead of hiding a rule from the overlap check.
- **The skill ships no subjects and no rules.** Both are the house's. A house with no catalog has no rules, and every command reports an empty list.
- **One load.** `formation house load --group <group>` reads the file from standard input and replaces the group's house withholds, classes, subjects and rules together. The opening colonel cannot load a catalog that expands its own authority or changes the entry that lets it decide. The entire load is refused with `own_authority`. The general can load it from a terminal.
- **Refused whole, changing nothing:** everything a grants file is refused for today, and for rules: a duplicate id (`rule_exists`), an unknown subject or rank (`unknown_subject`, `unknown_rank`), a `rule` over 240 characters or spanning lines (`rule_too_long`), a `supersedes`, `instead_of` or `beside` naming an id the file does not explain (§6), a replacement whose scope does not fit its word (`rule_scope_mismatch`, §6), and an unresolved overlap (`rule_overlap_unresolved`). The §6 reference, scope and overlap refusals among them are stage 2 work and won't be built (§11); the stage 1 load stores the links without running those checks.

```sh
formation rule add --id <slug> --to <rank|seat|all>… --about <subject>… [--workspace <ws>…] \
    --rule "<one sentence>" --source "<chat and time>" [--supersedes <id>…] [--instead-of <id>…] \
    [--beside <id>…] [--enforced-by "<gate>"]
formation rule retire <id> --source "<chat and time>"
formation rule list [--seat <seat>] [--workspace <ws>] [--about <subject>] [--retired] [--json]
formation rule show <id>
formation house check < catalog.json
```

`rule add` makes day rules only. `rule retire` refuses a house rule (`rule_standing`): change the catalog and load it again. `house check` validates catalog structure offline, so a change can be checked before the operator reads the diff. Only loading can verify that named seats exist in the applied roster.

**Passed over.**

| Alternative | Why not |
| --- | --- |
| Two files, one for grants and one for rules | Two diffs, two loads and two start steps for one subject. A direction that changes a grant and adds a rule would land in two places |
| A rule as a third grant effect beside `grant` and `withhold` | A grant is resolved to one answer per seat, class and workspace. Rules are a list, with several in force on one subject. One table would carry two meanings |
| Keep the alias and have it load rules too | A command named for grants that changes rules is a surprise at the call site |
| Rules as paragraphs in the house file with ids added by hand | Still unscoped and unqueryable, and the overlap check has nothing to read |

## 4. Which rules bind a seat

`formation rule list --seat <seat>` prints the rules in force for that seat. Through a pipe, which is how a seat reads them, each rule is one line: the id, the sentence, its subjects, the workspaces when they are not `all`, `day` or `house`, and the seat that relayed it. A seat that works across workspaces gets the rules for `all` first, then one section named `<ws>:` for each workspace that has something to show there after any `--about` filter: a rule for that workspace, or a rule for `all` that it replaces. A workspace with neither has no section. Each section lists the rules for its workspace, then one `not here:` line, indented two spaces, if it replaces any rule for `all`. That line names every such rule, joined by commas, as in `  not here: wide-drains, wide-wake`. A rule for several workspaces appears in the section of each one where an `instead_of` does not replace it. A rule for `all` appears only in the first part, never in a section.

On a terminal the list is a page to read, and its sections are subjects, not workspaces. Each rule stands once under its first subject, with its full text wrapped to the width. What every rule shares (audience, workspace, origin, relaying seat) is said once in the heading, and a rule that differs says so in a note under its text. The note names the workspaces a rule is in force in when they differ from the rest of the list (`in <ws>`), and, on a seat's list, any workspace where another rule stands in for it (`replaced in <ws>`). It names the rules it stands `instead of`, which it replaces in its own scope only, the rules it stands `beside`, and its other subjects (`also about`). The note does not show `supersedes`, which lists the rules this one replaces outright. `formation rule show <id>` prints that list on a `supersedes` line, with the source and date, and an active page's closing hint names that command. A retired page has no such hint, because its records can share an ID and `rule show` reads one record per ID. The heading names the `--about` and `--workspace` filters, so a short list does not read as the whole one. Retired records that share an ID each stand on the page. The heading and the closing hint go to stderr (STD-01 §R12). This page is not a table, so it is outside STD-01 §R14 and §R37: those keep one record on one line by cutting text, and a rule must not be cut, because seats and the operator act on its exact words. See [the decision](4_decisions.md#rules-on-a-terminal-are-a-page-not-a-table).

A rule binds a seat in a workspace when its `to` names the seat, its rank or `all`, and its `workspace` holds that workspace or is `all`.

- **A seat in a unit** (a lieutenant and the seats under it) lists the rules for its workspace and the rules for `all`.
- **A seat that works across the group** is the colonel, the major and any seat the roster gives no workspace. A rule for its rank that names workspaces binds it when it acts in one of them. Through a pipe, its list has the sections described above, each with at most one `not here:` line naming the rules for `all` that its workspace replaces. On a terminal there are no workspace sections: each rule stands once under its first subject, and its note says where it is in force (`in <ws>`, when that differs across the list) and any `replaced in <ws>`. `--workspace <ws>` narrows either list to one workspace.
- **A colonel's grants** reach the whole group, and so do the rules for its rank.
- **Nothing is hidden by specificity.** A rule for one seat and a rule for its rank both bind, and so do a rule for one workspace and a rule for `all`, because they may say different things about one subject. A rule stops binding a seat only when it is superseded or retired, or when a narrower rule names it in `instead_of` for that seat and workspace (§6).
- **A day rule** that supersedes a house rule hides the house rule for that group.
- **A workspace nobody is staffed for.** The catalog is standing and a day's roster is not, so a rule may name a workspace with no seat today. The load accepts it and names each such workspace in its result.

**Size (STD-08 §R1).** A seat's list is a bounded read. At the migration's count the colonel's list is 27 rules and a lieutenant's is 14, about 5 KB and 3 KB at the length limit, against 16 KB for the house file each seat is pointed at today. `house load` warns when any seat's list passes 32 rules or 8 KB. Both are starting values.

## 5. Where a seat meets its rules

A rule is of use only at the moment it applies. Formation can put a rule in front of a seat at four moments it already controls.

| Moment | What the seat sees |
| --- | --- |
| Its first turn, and again after a compaction or a refresh | The skill's first turn runs `formation rule list --seat <seat>`. `roster show` prints that command and the live rule count, not the rules |
| A rule changes | One envelope to each joined seat whose list changed: the id, the sentence and what it supersedes. The envelope is a notice to list again, for rules |
| It checks whether it may settle something | `formation grant list --seat` and `grant check` print, under each class, the rules whose subject names that class. A seat about to use its `operator` entry reads the drain rule there |
| It is about to act on a subject | `formation rule list --seat <seat> --about <subject>`, named in the role file beside the procedure the subject concerns |

- **The house file stops carrying directions.** After the migration its "Running the shift" prose is one line naming the catalog. Settings, vocabulary and history stay.
- **The colonel's log gains rules.** The turn that lists settlements under a grant also lists each rule entered or retired since the last one, so the general sees every day rule and can retire it. `rule list --relayed` lists the active rules a seat recorded for him, and `rule list --relayed --retired` lists the retired rules a seat recorded or retired for him, each with that seat; `rule show` says `general, relayed by <seat>`.
- **At close** the colonel lists the day's rules with the day's grants and asks once which to keep. Keeping one is a change to the house catalog.

**Passed over.** Printing every rule in the seat's brief: a rule list can reach several kilobytes, so `roster show` prints only the count. A host hook that matches a command and injects the rule: it needs a pattern per rule and a hook on every tool call. It is the right next step for a rule that keeps being missed, and `enforced_by` is where its result would be recorded. It is not proposed here.

## 6. Supersession and the overlap check

This section designs the stage 2 overlap check. Stage 2 is won't-build (the operator, 2026-12-19), so no command enforces it; it stands as the design record for the links stage 1 stores.

A machine cannot tell that two sentences contradict. It can tell that two rules are about the same subject for an overlapping set of seats, and it can refuse to record the second until someone has said how the two relate.

**Two rules overlap** when they share a subject, some seat is bound by both in the same workspace, and neither names the other in `supersedes`, `instead_of` or `beside`. A rule for `all` shares a workspace with every rule. Two rules on one subject for different workspaces do not overlap and need no word about each other: that is how workspaces get different rules.

A new rule disposes of each rule it overlaps in one of three ways.

| Word | What happens to the earlier rule | Scope the new rule must have |
| --- | --- | --- |
| `supersedes` | It leaves every list | Every seat and workspace the earlier rule binds. A narrower one is refused and told to use `instead_of` |
| `instead_of` | It stops binding where the new rule binds, and stays in force elsewhere | Some, not all, of the seats and workspaces the earlier rule binds. One that covers them all is refused and told to use `supersedes` |
| `beside` | Nothing. Both bind | Any |

Both refusals are `rule_scope_mismatch`. Without the check, a direction recorded for one workspace could retire a rule for all of them, or a replacement meant for everyone could leave the old rule standing in the workspaces it missed.

- **At `rule add`.** Formation lists every rule in force that would overlap the new one. The add is refused with `rule_overlap_unresolved` until each listed id appears in `--supersedes`, `--instead-of` or `--beside`. The refusal prints the overlapping rules in full, so the seat reads them at the moment it records the new direction.
- **Superseding.** The old rule leaves every list. Each seat it bound receives the envelope of §5. `rule list --retired` and `rule show` keep the lineage for the group.
- **Replacing in part.** The wider rule stays in the catalog and in every list outside the new rule's scope. Each seat that stops being bound by it receives the envelope. `rule show` on either rule names the other.
- **In the house catalog.** A superseded rule is removed from the file, and the new rule keeps its id in `supersedes`. The old text is in the file's history. The load refuses a `supersedes` id that is still present, and an `instead_of` or `beside` id that is absent (`rule_reference_invalid`).
- **At `house load` and `house check`.** Every overlapping pair in the file must be explained by one of the two. A catalog with an unexplained pair is refused whole.

The first observed failure would have gone like this: the seat records the new direction with the subject of decision requests, Formation prints the earlier rule on that subject, and the seat must supersede it or state that both stand.

**Cost.** Many rules on one subject need many `beside` entries. That pressure is intended: rules that must be read together are better merged into one.

**Passed over.** Comparing wording by a model at record time: it adds a model call to a record command and a judgment nobody can check. Warning without refusing: the house file's stale sentence shows what a warning nobody reads is worth.

## 7. Who records a rule

A rule records the general's words, so recording one is an act on his behalf.

- **Who.** The general from a terminal, or the seat in whose chat he said it. Grants have a separate [keeper check](../delegated-authority/2_design.md#effective-authority). Only the general from a terminal or the joined opening colonel records a grant or withhold. A seat that hears of a direction by relay does not record it. The relay cites the id.
- **From what.** `--source` is required: the chat and the time. Where a notes store is configured, the seat also records the decision entry with his words, and `source` names it. Formation checks neither. It carries the same trust his relayed words carry today.
- **Only his words.** A seat's own idea of a better practice is a lesson, or a request to him. It becomes a rule when he answers.
- **A rule never permits.** `request settle` and `grant check` read grants and withholds only. A sentence that says a rank may decide something has no effect as a rule; only a day grant can authorize it (`formation grant add`). A rule may narrow how a granted class is used. It cannot widen a limit.
- **Standing rules are the general's diff.** A day rule applies at once and ends with the group. It becomes standing only by a change to the house catalog, which he approves, for rules.
- **The tracker's records are the tracker's.** A rule about a tracker act, such as who starts a drain, instructs seats. What a session may do in the tracker is the tracker's own authority record and settings, and Formation writes neither.

**Passed over.** Rules the colonel makes on its own authority: the colonel already directs its units through orders on their records, and a second author would make every rule's standing a question. Marking a rule `self-entered` as grants are: most rules bind the seat that hears them, so the mark would be on nearly every one. The colonel's log lists every day rule instead.

## 8. Migration of the operator's house file

[The migration table](references/house-migration.md) places every direction in the house file read on 2026-12-07.

| Placement | Count |
| --- | --- |
| Becomes a rule | 29 |
| Already a grant; the prose goes | 2 |
| Stays prose: a setting, vocabulary, history or a pointer | 11 |
| Dropped: the skill already does it | 8 |

The migration is the operator's change in his own repository: the catalog gains `subjects` and `rules`, the house file loses the migrated prose, and he approves both as one diff. One row is a rule in its current form, not the sentence the house file still carries, which he replaced.

## 9. Skill changes

| File | Change |
| --- | --- |
| Authority reference | Names rules beside grants: a rule instructs and never permits. `grant list --seat` shows the rules attached to each class |
| Role files | The first-turn step lists the seat's rules. "Refresh and close" lists them again after a compaction |
| `roster show` | One `rules:` line with the command and the count |
| Start | Step 6 runs `house load`. The colonel records the rule count with the grants |
| Close-out | The day's rules are listed with the day's grants |
| Records reference | A direction of the general's that binds seats is a rule; the decision entry holds his words |
| Evaluation cases | A seat recording a direction that overlaps a rule in force; a seat asked to act against a rule on its list |

## 10. Compatibility

- Version 1 grants files remain supported through `formation house load` for standing withholds and allowed custom classes (whose holder is `general` or `nobody`). A positive grant or a rank holder on a custom class is refused with `standing_grant_removed`; use `formation grant add` for an explicit day grant. See the [usage guide](../../usage.md#standing-restrictions-and-house-rules) for the current compatibility contract.
- Rules, subjects and the retired list are new tables added by append-only schema steps. An older store upgrades in place.
- A group with no applied roster refuses `rule` commands with `no_roster`, as it refuses `grant`.

## 11. Build

Stage 1 has shipped and is the final stage. Stages 2 and 3 are won't-build (admiral, 2026-12-19) and will not be built.

1. **Shipped — the catalog and the lists.** Version 2 of the file, `house load` and `house check`, `rule list` and `rule show`, the seat card line and the first-turn step. The operator's house-file migration is an operational follow-up to this stage.
2. **Won't build — day rules and the overlap check.** `rule add` and `rule retire`, the refusal, mail on a change, the chief's log and the close-out step.
3. **Won't build — rules beside classes.** Subjects that name a class, and their rules in `grant list --seat` and `grant check`.

## 12. Verification

Rows naming `rule add`, day rules or the overlap refusal check stage 2 behaviour. Stage 2 is won't-build, so those rows are the design record, not planned test work.

| Result | Check |
| --- | --- |
| A seat sees only what binds it | With a rule for captains in two workspaces, `rule list --seat` shows it for those two captains and for no other captain |
| Workspaces can differ | Two rules on one subject for captains, each naming a different workspace, load with no `beside`; each captain lists its own |
| An exception stays an exception | With a rule for `all` and a rule for one workspace naming it in `instead_of`, that workspace's captain lists the narrower rule and every other captain the wider. The same pair with `supersedes` is refused |
| A seat that works across the room sees every scope | The chief's piped list shows a chief rule for one workspace in that workspace's section, and its terminal page names the workspace in the rule's note or the heading; `--workspace` narrows to it |
| A typo fails | A catalog whose rule names an undeclared subject is refused whole, and the room is unchanged |
| An overlap cannot be recorded silently | `rule add` on a subject with a rule in force for the same rank is refused and prints that rule; with `--supersedes <id>` it succeeds and the old rule leaves the list |
| Seats learn of a change | A joined seat bound by the superseded rule receives one envelope naming both ids |
| A stale pair cannot be loaded | A catalog with two unexplained same-subject rules for one rank is refused by `house check` and by the load |
| A rule permits nothing | With a rule whose sentence says a sergeant may land, `grant check --seat <sergeant> --class land` is still refused |
| A day rule ends | After the room closes, a new room that loads the same catalog does not list the day rule |
| The list is smaller than the prose | After the migration, the bytes of the longest seat list are under half the bytes the house file had |

## 13. Concerns & Honest Limitations

- **A seat can still not look.** The list is shorter and is put in front of the seat at four moments. Nothing makes a seat read it before an act Formation does not see, such as a sentence it writes to the operator.
- **The overlap check sees subjects, not meaning.** Two contradicting rules filed under different subjects pass. A subject list that is too fine hides conflicts, and one that is too coarse asks for `beside` on every add.
- **A misspelt workspace hides a rule.** A subject is declared in the catalog, so a typo is refused. A workspace is not, for rules: the load can only report the names no seat is staffed for, and someone has to read that line.
- **A seat that works across the group must know where it is acting.** The colonel's list labels a workspace's rules. Formation does not see which workspace an act concerns.
- **`beside` can be a rubber stamp.** It records that someone was shown the overlap, not that they weighed it.
- **Formation cannot prove the general said it.** Every session runs as the operator. The source, the `entered_by` field and the colonel's log are an audit trail, as for grants.
- **The counts come from one reading of one house file.** Another reader may split or merge a direction differently. The per-seat sizes are computed at the length limit, not from written rules.
- **Not measured:** how often a seat acts against a direction today. The three observed failures are from one shift.
- **Not read for this design:** the hook and mail delivery code, and the notes store's own design for its rule and preference tags.

## Task References

No public issue or pull request is cited.
