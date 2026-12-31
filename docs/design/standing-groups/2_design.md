---
title: Formation — Standing groups design
owner: codex
created_date: 2026-12-30
updated_date: 2026-12-31
status: Draft
feature: standing-groups
doc_role: design
type: design
summary: Group files, text resolution, units, explicit grants, shift transitions and the proposed CLI migration.
tags: [standing-groups]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [0-formation, delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation — Standing groups design

> This design is unbuilt. An [initial macOS trial](#macos-trial-december-2026) passed for the window and password check; app terminal panel, SSH, long lists, Linux and a session with screen control remain untried. [Current behavior](../0-formation/2_design.md#today)

[Overview](1_overview.md) · [Decisions](4_decisions.md) · [Project design](../0-formation/2_design.md)

All command examples below describe the proposed interface. See the
[usage guide](../../usage.md) for commands available today.

## Contents

- [1. Two files, one format](#1-two-files-one-format)
- [2. Which text applies](#2-which-text-applies)
- [3. Units](#3-units)
- [4. Grants](#4-grants)
- [5. A shift](#5-a-shift)
- [6. Commands](#6-commands)
- [7. One breaking release](#7-one-breaking-release)
- [8. Build order](#8-build-order)
- [9. Checks](#9-checks)
- [10. Concerns & Honest Limitations](#10-concerns--honest-limitations)
- [Task References](#task-references)

## 1. Two files, one format

| File | Contents | Editor |
| --- | --- | --- |
| `$HOME/.formation/formation.toml` | Shared units, duties, rules and classes. No group, workspace or grant | Machine commands or a person |
| `<repository>/formation.toml` | One named group, its workspaces and group-specific definitions, instructions and grants | Group commands or a person |

A team maintaining a handbook could register this group.

```toml
format = 1
group = "garden"
title = "Garden handbook"

[[workspace]]
id = "handbook"
repo = "example/handbook"

[[unit]]
id = "coordinator"
echelon = 2
workspace = "shares"
summary = "Coordinates the editorial queue and reports to the operator."

[[unit]]
id = "editor"
echelon = 1
workspace = "owns"
summary = "Maintains the handbook."

[[duty]]
id = "read-queue"
units = ["editor"]
phase = "starting"
text = "Read the last handoff and check open corrections."

[[rule]]
id = "cite-source"
text = "Cite a source for every change to a planting date."
source = "CONTRIBUTING.md"
```

A workspace may include a `selector` for the task tracker. A `class` defines
a kind of decision. A rule may use one `about` word to group related entries.
The old subject list, rule workspace and `supersedes`, `instead_of`, `beside`
and `enforced_by` fields retire. Explicit replacement covers text precedence.

Read a group file only at a path registered with `group add`. Searching parent
directories could accept instructions from a different project. Moving the
file requires `group update`. Reject unknown keys, duplicate identifiers
within a table and unresolved unit, class or workspace references with a
line number before applying any part of the file. Edits preserve comments
and leave commits to the repository's normal review process.

## 2. Which text applies

Collect duties and rules in increasing specificity. Apply shared defaults
first, then instructions for the unit, the group and finally that unit
within the group. Shipped and machine texts supply the first two levels.

```toml
[[duty]]
id = "check-queue"
units = ["editor"]
phase = "during"
text = "Check assigned corrections before taking a new one."
replaces = "shipped:own-queue"
```

The source and id identify a text. `machine:check-queue` and
`group:check-queue` coexist. An ambiguous short name produces an error
listing both. A replacement names a strictly wider rule or a duty of the
same phase. It applies only to seats receiving the replacement. A chain
leaves the narrowest applicable text. Reject equally specific replacements
for the same text that could reach the same seat. Report a missing target
at open and leave other texts intact.

Matching by id alone could silently hide an instruction introduced by a
later release. Explicit replacement avoids that, at the cost of leaving
contradictions for people to resolve. Units, classes and grants cannot
replace one another through this mechanism.

A seat or its operator can inspect the result with `roster show --texts`.

```text
editor-1    editor in garden     reports to coordinator-1
starting    Read the last handoff …            group:read-queue
during      Check assigned corrections …       group:check-queue replaces shipped:own-queue
always      Cite a source …                    group:cite-source
```

## 3. Units

A unit has an `id`, an optional `title` defaulting to the id, a `summary`,
a workspace relationship and optional `echelon` and `max_reports`. Each id
or title identifies exactly one unit. A group cannot redefine a shipped unit.
Echelons run from 1 to 9. Omitting the echelon makes a position advisory.

| Shipped unit | Title | Echelon | Workspace | Direct reports |
| --- | --- | --- | --- | --- |
| battalion | colonel | 4 | shares | unlimited |
| company | captain | 3 | none | up to five |
| platoon | lieutenant | 2 | owns | unlimited |
| squad | sergeant | 1 | shares | none |
| staff | major | advisory | shares | none |

The opening seat leads the shift, has its highest echelon and alone reports
to the operator. Reserve `general` for that person. Other seats report to
a higher echelon. Advisers report to a commander and have no subordinates.
A workspace has at most one owner per shift. A seat can own more than one.

### What a seat carries

- The assignment names its unit, workspaces, parent, provider, mode, scope,
  worktree and end condition.
- A stable assignment id and originating request id distinguish retries
  from conflicts. Attach handoff reports and reviews to the assignment.
- History records who changed it, through which superior, when, why and
  how they handled claims, evidence and the worktree.

Keep mode as a field and provider as a property of each seat. The squad's
duty limits helpers to two. New shifts have no separate deployment,
helper or mode-transition records. Older shifts retain their original
records and readers.

## 4. Grants

Only an explicit grant can authorize a decision. The lead can record
the operator's directions and run the shift. Choosing staffing independently
still requires a staffing grant. The classes `grant` and `credentials`
remain reserved.

| Property | Standing | Day |
| --- | --- | --- |
| Source | Group file plus local operator confirmation | Shift entry from the operator or authorized keeper |
| Recipient | Unit | Seat or unit |
| Effect | Grant | Grant or withhold |
| Lifetime | Present and confirmed in the shift's resolved copy | Through the end of the shift unless revoked |

```toml
[[grant]]
id = "editor-land"
units = ["editor"]
classes = ["land"]
workspaces = "all"
limit = "Only reviewed corrections with passing required checks. Exclude releases."
source = "Editorial policy"
```

The limit must include every condition. A reference to another editable
document could change what the operator meant to allow. Ship the former
`repair`, `ship`, `land` and `staffing` defaults as commented examples.

A workspace must be within the recipient's reach. A seat with workspaces
can act in those workspaces. One without them can reach workspaces below
it. The lead can reach the group. Reach limits the scope of existing grants.

### What is confirmed

Expand each grant into one statement per unit, class and workspace. Expand
`all` against the registered workspace list. Bind each statement to all of
these details.

- Group name and random registration id.
- Unit id, echelon and workspace relationship.
- Class name and full definition.
- Workspace name, repository and whether selected by name or `all`.
- Effect and full limit.

Changes to any part, including a shipped definition, require fresh
confirmation for the affected statements. Adding a workspace to `all`
leaves the existing statements valid and the new one unconfirmed.
Re-registering a name or copying a repository to another machine transfers
no approvals.

### The operator's confirmation

1. `grant confirm --group garden` reads the registration, file and current
   confirmations once. Formation opens its own window with the complete
   fixed list, including each expanded workspace. Show which statements
   are new, confirmed or removed.
2. The operator accepts the full set or cancels. To approve a smaller set,
   cancel and edit the file first. The operating system then verifies the
   person by password or fingerprint.
3. Recheck every input and revision. Abort if anything changed, including
   a confirmation that ended and reappeared during the interaction.
4. Save all statement digests in one transaction with time, method and
   machine in the local store.

Cancellation, timeout, failed verification or a missing window or system
check leaves nothing confirmed by the attempt. Use day grants when a host
cannot support the mechanism. The proposed Linux check uses polkit and
remains untried.

#### macOS trial, December 2026

On 2026-12-31 the operator ran a disposable standalone macOS trial outside
Formation. No shipped code was added and no grants were written.

- **Launch checks:** 8 simulated launch cases passed, and a chat probe
  invocation was refused without opening a window.
- **Operator runs on macOS:** pressing Return cancelled before
  authentication; cancelling the system prompt returned `NO`; entering the
  operator's password returned `YES`; an unrecognized terminal was refused
  without opening a window.
- **Result:** passed for the confirmation window and system password check
  on macOS.
- **Not tested:** an app terminal panel by hand, SSH, long grant lists,
  Linux (polkit) and a session with screen control.
- **Follow-ups for a real build:** render a scrollable full list, support
  additional terminal apps, report timeouts distinctly, note that click
  origin is not authenticated by a session marker or button, and do not
  treat Apple Watch-only authentication as password or Touch ID verification.

For operator-only actions, treat an app terminal marked as session-owned
as that session. This helps prevent accidental use. A missing marker cannot
prove who is present, which is why a lasting grant requires the window
and the independent system check.

### How long a confirmation lasts

At open, reload or confirmation, observing that a statement has disappeared
ends its confirmation for future copies. Restoring it requires another
confirmation. A removal and restoration between reads goes unseen.
An active shift keeps its copy until reload. Use a day withhold to suspend
a right immediately.

### Which grant wins

Compare in order. Stop at the first difference.

1. Day before standing.
2. Seat before unit.
3. Named workspace before `all`.
4. Later entry before earlier.
5. Withhold before grant at the same time.

A day withhold across all workspaces therefore beats a standing grant for
one named repository. Reject duplicate standing statements of equal
specificity. File order cannot settle a tie.

### No seat widens itself

Retain [one keeper](../delegated-authority/4_decisions.md#the-authority-record-has-one-keeper)
and the [restriction on self-grants](../delegated-authority/4_decisions.md#no-seat-widens-its-own-authority).
Before a grant, roster, unit, workspace or reload change, compare the
writer's effective rights before and after. Refuse an added class or
workspace, a changed limit or the return of a withheld right. Only the
operator can make such a change for that seat. At opening, confirmed
statements apply before there are day entries.

## 5. A shift

`shift open` reads a staffing plan on standard input. Each seat has a
unit, workspaces, parent, provider, model and brief. Select the explicitly
named group, otherwise the registered repository containing the current
directory, otherwise the sole registered group. Refuse ambiguous selection.

Validate both files and the plan. Resolve instructions, compare standing
grants with confirmations and save the definition with its digest and
commit or `uncommitted`. Link the group's last closed shift. Show changes
since then and unconfirmed grants. Subsequent checks read the stored copy.

### Change the definition during a shift

`shift update --reload` checks the complete definition against active
assignments. Refuse missing units or workspaces, invalid reporting,
duplicate owners or a lead below the highest echelon.

Retain day entries with their original class text and repository. Refuse
a missing recipient, a changed class or a reassigned workspace and name
the entry to revoke. A day grant for `all` covers the original set.
A day withhold for `all` also covers additions. Recompute rights and apply
the [self-grant check](#no-seat-widens-itself).

Commit the copy only if the shift and confirmation revisions still match.
Record both digests, actor and time, and enqueue one message per affected
seat in that same transaction. Delivery can retry after commit. A duty
report counts only against the text digest it covered, including at close.

With `--now`, an edit can reload immediately if it is the sole pending
difference. Otherwise refuse before writing and list the other changes.
Write the file first. If a concurrent shift change then prevents reload,
report the saved edit and unchanged shift and name the explicit reload
command. The file edit alone cannot create authority.

### Read earlier shifts

| Record | Reader |
| --- | --- |
| Last closed shift's roster | Every seat in the group |
| That shift's handoff | Lead sees all. Other seats see reports for their repositories, matched by repository identity |
| Reports for a departed workspace | Lead only among current seats |
| Earlier mail, requests, stored files and older handoffs | Operator at a terminal, except for the open questions below |

Reusing a seat name or workspace label conveys no access. Mail between
groups stays out of scope.

### Close

Owners file handoffs and the lead files the summary. Without owners the
lead's summary and confirmation suffice. Seats, assignments, mail, watches,
day grants, duty reports and handoffs remain with their shift.

Only open requests held by the operator carry forward. Between shifts
`request list --waiting general --group garden` shows them. At the next
open, carry each once, keyed by originating shift and request id. Preserve
text, options, id, origin and holder. Leave the source record alone.

The new lead sees just those requests, records the operator's answer and
receives it alone if the original seat is gone. An answered question
cannot reappear on retry or in a later shift. Requests still held by seats
stay behind and belong in the handoff.

## 6. Commands

These are proposed verbs and scopes.

| Command | Verbs | Scope |
| --- | --- | --- |
| `group` | add, list, show, update | Registered group |
| `unit` | add, list, show, update | Definitions |
| `duty` | add, list, show, update | Instructions |
| `duty` | report, verify, block, waive, handoff | Shift reports |
| `rule` | add, list, show, update | Instructions |
| `grant` | add, withhold, revoke, list, check, confirm | Day entries in a shift. Standing grants with `--group`. Withholds are day-only |
| `shift` | open, list, show, update, handoff, close | Working session |
| `roster` | add, list, show, update, retire, start | Assigned seats |

`--group` selects a standing definition. `--shift` and `FORMATION_SHIFT`
select a working session. Refuse unknown identifiers, conflicting scopes
and flags that disagree with environment variables before acting.
Use `update <id> --remove` to delete a definition entry. Edits to units,
duties and rules target machine defaults without a group. Group edits,
including grant edits, can request `--now`.

| Current operation | Proposed equivalent |
| --- | --- |
| `group add` or `group check` with a plan | `shift open` or `shift open --check` |
| `group apply` | `shift update` with a plan |
| `group update`, `group handoff`, `group close` | Same verbs on `shift` |
| `group start` | `roster start` |
| `unit add platoon handbook` | `roster add handbook-lt --unit platoon --workspace handbook` |
| `unit move`, `unit update --mode` | `roster update --reports-to` or `--mode` |
| `unit list --deployed`, `unit retire` | `roster list`, `roster retire` |
| `unit kinds`, `rank show lieutenant` | `unit list`, `unit show lieutenant` |
| `house check`, `house load` | `group show` checks the file. Opening a shift loads it |

### New output and its readers

| Output | Purpose | Size after repeated use |
| --- | --- | --- |
| Resolved texts | Seats check duties and rules. Operators inspect replacements | One line per applicable text, independent of shift count |
| Changes at open | Lead briefs the team | Only differences from the previous shift plus pending confirmations |
| Confirmation | Operator reviews scope and limits | Every current statement, grouping common fields and listing each workspace |
| Reload notice | Affected seats reread their instructions or rights | One per affected seat per change, under 500 bytes each. 24 changes produce at most 24 per seat |

## 7. One breaking release

Upgrade between shifts. Refuse while any shift is open. Back up the home,
update the CLI and plugin together, translate duties and the house catalog,
register the groups and optionally adopt earlier shifts. Confirm eligible
standing grants before opening the first new shift.

- Add registration, confirmation, shift membership and seat fields in one
  schema step. Retain existing `group_` tables and original records. External
  records keep the working session id.
- An operator can adopt a closed shift with `group update --adopt` and undo
  it with `--release`. Key each by source store and original name. Permit
  one group per shift. Repetition is harmless. Audit both operations.
- Reserve `g-<number>` for machine-wide shift ids. Reject group names equal
  to any stored shift name. Read old rank names through the unit mapping.
- For one release `--group` and `FORMATION_GROUP` with an old shift id,
  free name or store path reach that shift only. Warn with the replacement
  flag or variable. Even `grant add` in this form cannot edit a group file.
  Reject ambiguous sources and standing names in the old variable.
- After the warning release reject obsolete selectors with exit 2 and
  name their replacements. Recognize and refuse old command forms with
  changed meanings before writes. Refuse removed verbs for one release
  with the replacement command, then remove them.
- Ignore a leftover `duty.toml` with a warning on affected commands for
  one release, then report a load error. Refuse `house load` and point to
  the replacement file. Hooks retain session-based lookup.
- Withdraw the planned change to bare `unit list`. It continues to show
  definitions.

## 8. Build order

The following sequence is a plan. No work here has started. Keep existing
behavior through step 14 and review each step separately.

1. Rename internal group types to shift.
2. Describe shipped units in data while preserving current reporting checks.
3. Read assignments through seats, retaining older readers.
4. Add transactional seat writes and failure tests behind the existing writer.
5. Register groups and support adoption.
6. Validate both files and resolve texts with provenance.
7. Open from a stored group definition and show changes.
8. Connect the prior handoff, roster and unanswered questions. Review access.
9. Complete the remaining trial cases for the full window and system check
   on macOS and Linux (app terminal panel by hand, SSH, long lists, Linux
   and a session with screen control; the initial macOS window and password
   check passed on 2026-12-31). Record the results. If any required case
   falls short, return the decision to the operator before proceeding.
10. Implement statements, digests and confirmation with security review.
11. Review the grant comparison and protection against self-grants.
12. Add reload with security review.
13. Preserve comments during edits and support immediate reload.
14. Test the proposed parser, reporting relationships and old-form refusals
    before exposing them.
15. Switch commands, golden output and usage tables together. Review security.
16. Update the skill and first-shift instructions.
17. Verify one real shift in each of two groups before release.

Hold releases from the integration branch between the switch and final
verification. Base urgent fixes to the earlier version on its release tag.

## 9. Checks

| Exercise | Expected observation |
| --- | --- |
| Add a grant by hand, then change a confirmed limit, class or echelon | The new statement is visible and refused until confirmed |
| Expand `all` to another repository | Old statements still work. The added one requires confirmation |
| Invoke from a marked session, cancel the window or lose verification | No confirmation is stored |
| Change a file or registration during confirmation, or remove and restore a statement across reads | Stale approval fails. The restored statement needs fresh confirmation |
| Move a lead into a stronger unit, revoke its withhold or reload a wider assignment | No operation increases the writer's rights |
| Withhold across all workspaces, then add one | Both named standing grants and newly added workspaces remain restricted |
| Retarget a workspace covered by a day entry | Refuse reload and identify the entry |
| Interrupt reload at each write, repeat delivery and race another edit | One committed change and notice per affected seat, or neither. A saved file alone grants nothing |
| Register a custom unit, repeat a text id and chain replacements | Zero default rights. Both unrelated texts survive. Only the narrowest replacement survives a chain |
| Add a nested foreign file or two equally specific replacements | Ignore the foreign file and refuse the conflicting definition |
| Drop a workspace, rename a repository label and reuse a seat name | Handoff follows repository identity. Earlier mail stays private |
| Open twice with an operator question, a resolved request and a seat request | Only the first carries once. Answer it and verify it stays closed in the following shift |
| Adopt older stores twice, including duplicate names and missing unit records | Original reads are unchanged. Each source belongs to at most one group |
| Supply old selectors, conflicting variables or obsolete deployment verbs | A unique old selector warns. Ambiguous or unsafe calls fail before writes |

## 10. Concerns & Honest Limitations

The window cannot establish that someone read every line. A program with
access to the same account might alter local records or imitate a dialog.
This design claims no compliance with STD-05 §R21 before trial and review.

People judge the meaning of limits. Separate clients can use existing
credentials outside Formation. Review group files carefully because changed
instructions reach future shifts even when no grant changes. A replacement
can also hide improvements to an earlier shipped text.

A team without confirmed grants must send more decisions to the operator.
While the initial macOS window and password check passed, the remaining
trial cases (app terminal panel, SSH, long lists, Linux and a session with
screen control) must still establish where confirmation is viable. Click
origin is not authenticated by a session marker or button, and Apple
Watch-only authentication cannot establish password or Touch ID
verification. Preservation of unusual TOML formatting and compatibility
with existing scripts still need testing.

## Task References

- No public reference yet.
