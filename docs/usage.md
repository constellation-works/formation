---
type: guide
summary: How an operator runs a shift in practice — what to say to the chief, the commands worth typing yourself, and what to do when something refuses.
reader: an operator who has never run a Formation shift
question: how do I run a shift in practice?
created_date: 2026-11-24
updated_date: 2026-12-21
last_validated: 2026-12-20
---

# Using Formation

You run a shift by opening a chat with the chief, typing the workspaces you want staffed, answering the decisions it brings you, and ending with `formation-complete`.

A **shift** is a period of coordinated work across one or more **workspaces** (projects tracked by [Orbit](https://github.com/constellation-works/orbit)). You act as the **general** (the human operator), while the **colonel** (`0-colonel`, the chat you start in) staffs a **lieutenant** (`<repo>-lt`) per repository. Some sections below still describe rooms from before version 2, where the same roles were called admiral, chief and captain.

See [Your first shift](first-shift.md) for the full walk-through before your first run. Run `formation <command> --help` for every flag, or read the [Formation skill](../plugin/skills/formation/SKILL.md) for what the agents run.

For other Formation topics, see the [documentation map](https://github.com/constellation-works/formation/blob/agent-main/docs/README.md).

**On this page**

- [Running a shift](#running-a-shift)
- [Room status](#room-status)
- [Local inbox](#local-inbox)
- [Requests and authority](#requests-and-authority)
- [Seat cards](#seat-cards)
- [Verification artifacts](#verification-artifacts)
- [Watching](#watching)
- [Hooks](#hooks)
- [Plugin package](#plugin-package)
- [Transition and compatibility](#transition-and-compatibility)
- [When something refuses](#when-something-refuses)
- [Reference](#reference)

## Running a shift

A **seat** is one named AI session in the shift. A **platoon** is the team for one repository. In `attack` mode its sergeants work the backlog by hand. In `defend` mode Orbit's automation works it and the lieutenant handles exceptions.

| You want | What to type | Where to type it |
| --- | --- | --- |
| Open a shift | `formation orbit attack, scribe defend` | A new chat (it becomes the colonel) |
| Take a seat by hand | `formation seat orbit-lt g-23` (`formation seat <seat> <group>`) | That seat's chat |
| Check progress | `status` in chat, or `formation --cli-version 2 status` in a terminal | The colonel's chat, or your terminal |
| Add a repository | `add canon in defend mode` | The colonel's chat |
| Switch a mode | `switch scribe to attack` | The colonel's chat |
| Get more help | `add a sergeant to orbit for the dashboard` | The colonel's or lieutenant's chat |
| Grant day authority | `orbit's lieutenant can start drains today` | The colonel's chat |
| End the shift | `formation-complete` (closes the group, or one platoon in a lieutenant's chat) | The colonel's or lieutenant's chat |

Your words in chat are what count. A message between seats is a request, never your approval. If a seat lacks authority for an action, the ask goes up its chain and the colonel brings it to you.

## Room status

With `--cli-version 2`, status reads the selected group's current revision. It shows each
platoon's reporting parent, effective and requested mode, pickup gaps, and current seat
assignments. A pending replacement appears alongside the incumbent's presence. Open requests
appear as missed follow-ups one hour after the last holder or state change. Unavailable mail,
requests or watch data stay visible as gaps. Use `--after-revision <n>` to page the group
changes in JSON, taking `next_after` as the next cursor. `--full` shows visible reasons and
evidence references in the text view. Status reads leave history and presence untouched.


A terminal with no agent session is you, the admiral. Run `formation status` to inspect seats, your inbox, open requests, the **watch reader** (the process running timed checks) and recent mail:

```sh
formation status
watch -n 5 formation status   # keep it open in a pane
```

When exactly one active, readable group/room exists on your machine and no room is unreadable, contextual terminal commands (`status`, `roster show`, `roster close`, `card`, `mail`, `watch`, `grant`, `house load`, `rule`, and `request`) find it on their own. Otherwise pass `--group <name>` (or `--room <name>`) or set `FORMATION_GROUP` (or `FORMATION_ROOM`). Run `formation roster list` to list active and closed rooms. Use `formation roster show` (or `formation roster show <room>`) to inspect its planned seats and presence; text shows each seat's ordered, deduplicated assigned workspaces, and JSON carries them in `workspaces` while retaining `workspace` as the primary assignment.

Global flags `--cli-version <1|2>` (default `1`, independent of stored room schema) and `--group <NAME|PATH>` are accepted before or after subcommands. Target resolution across contextual commands follows one order: explicit CLI selector (`--group`, `--room`, or positional `ROOM`), then environment (`FORMATION_GROUP` or `FORMATION_ROOM`), then a verified joined session, then the sole active readable group on a terminal without an agent session or non-admiral `--as`. Conflicting selectors (such as `--group` with `--room` or `ROOM`, repeated `--group`/`--room`/`--cli-version`, both `FORMATION_GROUP` and `FORMATION_ROOM` without a CLI override, or `--group` on non-group commands such as `init`, `update`, `completions`, `hook`, `roster check`, v1 `roster list`, `group list`, `rank list`, `rank show`, `unit list` without `--deployed`, `unit show` for a reserved unit kind, `duty check`, offline `duty list` and `duty show`, `group add`, `group check`, and `house check`), ambiguous active targets, and unsupported `--cli-version` values refuse before reading stdin or opening storage.

Global platoon-command definitions are readable offline without joining a group under both `--cli-version 1` and `--cli-version 2`: `formation rank list` and `formation rank show <rank>` print full-name rank duties, limits and eligible commands (`general`, `colonel`, `major`, `captain`, `lieutenant`, `sergeant`, `private`; there is no `aide`), and `formation unit list` and `formation unit show <unit>` explain reserved unit kinds (`army-group`, `battalion`, `company`, `platoon`, `squad`). Under `--cli-version 2`, `formation group list [--status active|suspended|closed]` reads groups from the shared per-home `formation.sqlite3` database and unimported legacy rooms without scanning `<home>/groups/` or converting legacy shifts; `formation group show [GROUP]` inspects one group or historical room retaining original ranks, IDs and closure state without joining or writing events; `formation unit list --deployed` lists deployed unit instances; and `formation unit show <instance>` resolves a non-reserved unit instance while `formation unit show <kind>` keeps explaining the definition. Model lineups stay external policy and offline checks grant no routes.

Manage repository platoons and feature squads under `--cli-version 2` as the colonel's verified session or the general (`colonel_required`, `unauthorized_session`): `formation --cli-version 2 unit add platoon <id> --provider <family> --mode <attack|defend> [--repo <repo>] [--parent <battalion|company>]` opens one repository platoon (`attack` creates its lieutenant and one initial sergeant; `defend` starts with the lieutenant alone and permits temporary squad help; unique repo per group, up to five platoons per company). `formation --cli-version 2 unit add squad <id> --parent <platoon> --reason <text> --scope <path> --exit-condition <text> [--via <superior>] [--worktree <name>] [--request-id <key>] [--private <id[:provider]>]...` reinforces an attack or defend platoon with a distinct sergeant seat, consolidating through the company captain when present (`superior_required`, `invalid_superior`), rejecting overlapping write scopes or worktrees (`overlapping_scope`), wrong provider families (`mixed_platoon_provider`), and more than two concurrent private helpers (`squad_member_limit`). Privates are temporary same-family helpers under the sergeant and create zero Formation seats. Replaying an identical active reinforcement returns its existing seat without adding another. `formation --cli-version 2 unit retire <platoon|squad> <id> --confirm --claims <text> --evidence <ref>... --worktree <text> --helper-results <text> [--pickup-by <seat>]` permanently retires a unit without creating or deleting seat folders or altering any durable artifact's original author, verifies cited `art-*` references are `ready`, reconciles active privates, refuses abandonment (`retirement_abandonment`), occupied obligations (`seat_obligations`) and removal of the last required attack squad (`last_attack_squad`), and reserves retired unit and seat IDs against reactivation (`unit_retired`, `seat_retired`).

### Change the reporting tree

Six quiet platoons can report directly to the colonel. Group busy repositories
under a prepared captain when shared work needs coordination. Each company
takes one to five platoons. Have the captain join the intended seat first.
Verify the occupant and generation, then run the structural commands from
the bound colonel session. Use the current group revision for each change.

```sh
formation --cli-version 2 unit add company tools --platoon scribe --seat tools-capt --generation 1 --authorize-expansion --revision 1 --reason "Coordinate shared releases" --group g-23
formation --cli-version 2 unit move canon --parent tools --generation 1 --authorize-expansion --revision 2 --reason "Share release review" --group g-23
formation --cli-version 2 unit retire company tools --confirm --revision 3 --reason "Return coordination to HQ" --group g-23
```

`--authorize-expansion` explicitly extends captain reach to the incoming
repository. To return one member to the battalion, use its ID as `--parent`
and omit the captain options. Moving the final member retires the company.
Active platoon sessions, claims and worktrees stay with their owners.
Requests held by a former superior follow the new route when needed. Watches
added by moving members follow them, and remaining watches of a retiring
captain transfer at retirement. A name collision rolls back the change.

A successful change can still list pending recipients. After those seats
join, run `formation --cli-version 2 unit move --retry --revision 2 --group g-23`
with the committed revision. The retry queues missing notices once. Check
mail delivery and acknowledgement separately.

Open a group from a platoon plan with `formation --cli-version 2 group add --attempt <key> [--scribe-id <id>] [--title <text>] < plan.json`; [examples/plan.json](../examples/plan.json) is the opening order with four platoons and an architecture major. Pass the group ID Scribe returned with `--scribe-id`; without it Formation allocates a unique local ID. Before anything is written, the plan must validate (one battalion, so one opening colonel) and `duty.toml` must pass one complete read; a missing or invalid file creates no group. One transaction then records the group, its opening attempt, the exact `duty.toml` text and digest, the planned seats and a pending host start for each, which names the `mail join` that completes it. Formation starts no host and creates no room database, session pointer or `groups/<id>/` directory; the artifact tree appears with the first saved artifact. Repeating the same `--attempt` returns the same group from the pinned snapshot, even after `duty.toml` changes or disappears, while a different plan, title or ID under that attempt (`group_plan_conflict`, `group_identity_conflict`) commits nothing. `formation group check < plan.json` validates the same plan offline and grants no routes.

`formation --cli-version 2 group apply <group> --revision <n> < plan.json` previews the seats a full plan adds, changes and removes; add `--confirm` to commit them as one revision. New seats inherit the duty snapshot pinned at opening. Both preview and confirmation reject changes to an existing platoon’s mode or parent with `handoff_required`. Use `unit update --mode` or `unit move` to complete the handoff. A plan must keep the battalion and opening colonel and cannot remove or reassign a seat a session has held (`membership_lifecycle`); those changes belong to the roster lifecycle. Both preview and confirmation also refuse with `membership_lifecycle`, naming the seats involved, when removing a seat would strand an active direct report — including an offline seat or a seat managed outside the plan, and an in-plan seat whose reporting line was changed with `roster update` — or when the plan newly assigns an active seat to report to a retired seat. To retry, first reassign each active report to an active parent (a valid reporting change in the plan or `roster update <seat> --reports-to <parent>`) or retire it through the roster lifecycle (`roster retire <seat> --confirm`), choosing an active parent wherever the plan pointed at a retired seat; retired reports do not block removal. `formation --cli-version 2 group update <group> --revision <n>` takes exactly one of `--title <text>`, `--clear-title`, `--suspend` or `--resume` (`--reason <text>` records why). Suspension keeps every seat binding, claim and history entry and refuses `group apply` with `group_state`, with or without `--confirm`, until the group resumes; a closed group likewise refuses `group apply` with `group_state`. Both refuse a stale `--revision` with `stale_group_revision`, and a legacy room stays on its existing writer (`legacy_writer`). Only the colonel's session, or a caller with no agent session (the general), changes a group (`colonel_required`). A session that holds no active seat (unbound, retired or superseded by a newer join) is not the general and refuses with `unauthorized_session`, checked again inside the write so a session retired or rebound mid-command commits nothing.

### Filing group handoff reports

Use `formation --cli-version 2 group handoff <id> --json` to read a group's current reports
or its frozen archive. Use `--markdown` for a portable view and add `--unit <platoon>` to
select one platoon. Closed legacy rooms report unavailable handoff history. A joined lieutenant can
file the report for the platoon they command. The joined colonel files the group summary.
The local operator terminal can read the whole document, including an archive. A joined seat
reads the reports in its command scope. The default text and Markdown put `> ` before every line of
report text and state that a report is a record that grants no authority.

```sh
formation --cli-version 2 group handoff g-23 --unit orbit --write --revision 0 --evidence-file checks.txt < orbit.md
formation --cli-version 2 group handoff g-23 --write --revision 0 --review orbit=1 < summary.md
```

The report revision starts at zero before the first write. Use the latest displayed revision
to edit a draft. Repeat `--evidence-file PATH` to attach local files or
`--evidence GROUP/ARTIFACT` to cite an existing artifact. Formation saves attachments
with handoff visibility and returns their qualified references in the report.
An attachment becomes ready only when the report that cites it is filed. A refused write can
leave an unpublished (`pending` or `failed`) artifact entry, which repeating the write with the
same file at the same group revision reuses.
Repeat `--review UNIT=REVISION` for each platoon covered by the summary. A changed report requires
another review. The write does not close the group or settle duties, grants, claims or requests.

### Picking up a prior handoff

Open from the local operator terminal to pin a predecessor. Use `group add --from <closed-group>`
to select explicitly. With the same battalion and repository set, Formation picks a unique
latest group in an existing chain. If two independent closed groups fit, choose with `--from`.
A first group has no predecessor. An opening attempt pins the source and closure revision once,
so retries preserve both even when another group closes. Closed legacy rooms can be selected
explicitly and report handoff history as unavailable.

From a joined successor seat, read that exact source with
`formation --cli-version 2 group handoff <prior-group> --unit <platoon> --markdown`. Use `--json`
for the same source, scope, and revision. The successor colonel can read the group document.
Other seats see their repository scopes. The reader verifies handoff-visible artifacts in the
originating group. An unavailable citation appears as a gap without the private path or bytes.
Reading the handoff leaves live authority, claims, requests and drains with their current owners.

### Closing a version 2 group

Finish duty reporting and verification before suspending the group. Reconcile seats from the
leaves up, release reader and hook leases, and verify which claims, candidates and worktrees
remain under external ownership. Suspension stops new assignments and retains existing claims.
The closing general or verified colonel supplies a saved inventory artifact pinned to the
suspended revision. No command in this sequence changes an external drain or deletes evidence.

From the joined closing seat, save an owned JSON inventory file of at most 64 KiB.
Use the suspended revision returned by `group update`. For verified closure the inventory
has this shape:

```json
{
  "closer_confirmation": {"revision": 2, "no_outside_writers": true},
  "reconciled": true,
  "active_writers": [],
  "evidence": ["g-23/art-<id>"],
  "outstanding": []
}
```

`closer_confirmation` is the closer's own word that no drain or other outside writer still works
for the group. Check first, then name the suspended revision. The archive keeps who confirmed, when
and for which revision, from Formation's own record of the saved file, and says that it is a
statement and not a verified observation. The file must be saved by the seat that closes. When the
general closes from a terminal, the colonel saves it. Without the confirmation the close refuses
and prints the line to add.

A host can have a fence checker, which then decides instead. Formation ships none. Where one is
installed, the inventory names its fence as
`"admission_fence": {"id": "close-fence", "owner": "external-owner"}` and a confirmation is not
enough. The external owner must already have established the fence. Formation calls the separately
installed `formation-close-fence status --group <id> --revision <n> --fence <id>` adapter.
The system administrator installs the adapter and its one-line `owner` declaration
in the root-owned directory `/etc/formation/close-fence/`. Formation refuses links and
directories or files writable by other users. The verifier runs from its absolute path
with a fixed system PATH, and the inventory owner must match the declaration. The adapter reads the external owner's current
lease and returns a JSON object containing `id`, `owner`, `group`, `revision`, `active`,
`active_writers` and `valid_until` (Unix seconds). An active lease guarantees that the
external owner keeps admission fenced until that time. An adapter that is incomplete, unprotected
or fails, a mismatched owner, an expired lease or any live writer refuses both close outcomes.
Formation never falls back to the confirmation then.

Use immutable `GROUP/ARTIFACT` references for required evidence. A close refuses live writers,
pending host starts, wake reservations and live leases. For a verified close, every required
starting and closing duty must have current independently verified evidence, and watches,
requests, private helper results and pending mode handoffs must be reconciled. Every platoon,
including a retired platoon, needs a report at its reviewed revision in the current colonel's
summary. The close transaction freezes these reports and the seat history. A waiver remains in history and does
not count as verification. Scratch can be removed after its evidence verifies in the artifact
store.

Save the file from the joined closing seat, then confirm with the returned `artifact_id`.
A closing operator may also use an existing inventory ID for the same suspended revision.

```sh
formation --cli-version 2 group close g-23 --revision 2 --inventory-file inventory.json --json
formation --cli-version 2 group close g-23 --revision 2 --inventory "$artifact_id" --confirm
```

For acknowledged gaps, the named successor records acceptance from their own joined seat in
the suspended group. Use the exact gap ID printed by verified close.

```sh
formation --cli-version 2 group handoff g-23 --accept duty/orbit-lt/closing --group-revision 2 --json
```

For each outstanding item, supply `item`, `successor`, `next_action` and the returned
`reference` as `acceptance` in the inventory. Formation binds the receipt to the
group, revision, item and issuing seat. Save the completed inventory and add
`--incomplete <reason>` to the confirmation. The archive preserves gaps and durable
references. An identical confirmation returns the same archive. Use `roster close` for a
legacy room.

### Importing closed history

Run `formation --cli-version 2 group import <room> --json` to preview a closed legacy
room or singleton group under the Formation home's `rooms/` directory. The preview shows the
source schema, committed row counts and private file inventory. Review the fingerprint,
then repeat with `--confirm --fingerprint <digest>`. Repeat `--evidence <relative-file>` for
the exact files to publish as historical artifacts, such as `seats/orbit-sgt/review.log`.
An import requires the local operator. It refuses changed input, conflicting identities,
unsafe paths, live SQLite writers and unexpired leases.

The archived copy retains the original roster labels, mail and acknowledgments. Private files
stay in place and in the recovery backup. The selected files have historical seat provenance
when available, with unknown occupants left unknown. The archive grants no routes or
authority, creates no live seat folders, and never activates old briefs, mute files or holds.
The original room remains readable. Version 2 group readers show the imported history once.
Both the recorded room name and the original group ID select the pinned archived view.
The room name stays reserved if the original directory is moved. Version 1 `mail join`
refuses to reuse it, and version 2 group allocation skips it.
If an archive is unavailable, fails its integrity check or holds a record that cannot be
summarized, `group list` omits that group, names its room on stderr and lists the others.
`group show` on an unavailable or damaged archive refuses.
A normal home backup includes the archive and original private files.
A retry of the same preview and evidence selection returns the original manifest.


`formation --cli-version 2 group start <group> [--seat <seat>]...` defaults to all non-retired planned seats. After caller and group admission, explicitly selecting a retired planned seat returns `seat_retired` before any host work. When no seat is selected, a seat that retires while the run is under way is skipped with a line in `notices`, and the rest of the batch continues. Pickup follows hierarchy order, the colonel and majors first, then any company captains, and then the platoons in plan order. Before launching a seat (`start`) or checking a hand-joined seat (`status --session`), it records a fresh start token and the occupant generation it expects; a `status` retry for a `starting` seat reuses the stored token, and `rename` sends `--session` and `--title` with no start token. Every request runs the seat provider's host adapter, `formation-host-<provider>` from `PATH`, outside any database lock. The provider comes from the group's plan. The model, effort and workspace come from the seat's current roster entry (its first assigned workspace), which `roster update` can change or clear after opening; a cleared value sends no flag and is not checked. Only a reply that names a valid session ID with that provider, and with the model and effort the roster sets, binds the seat: the binding, indexed session route, occupant generation and the verified provider, model and effort commit in one transaction, and the seat shows `online`. A wrong provider, a different or unavailable model, an invalid session ID or a session that already holds another seat leaves the seat `failed` with the action that completes it; Formation never substitutes a provider or model. To accept a different model or effort, change the seat first with `roster update <seat> --model <value>` or `--effort <value>`, or clear it with `--clear-model` or `--clear-effort`; editing only the plan can leave a roster override in place. A seat that an interrupted run left `starting` is reconciled with the adapter by its token before anything is launched again, so a retry starts only the missing session; an adapter that cannot answer, or one missing from `PATH` while a start is `starting`, leaves it `uncertain` and keeps the pending token (when the adapter is missing, `reason: host_adapter_missing` and `action` names the reconciliation command instead of a `mail join`).

One run at a time sends a seat's adapter requests. It holds the advisory lock `starts/<group>/<seat>.lock` in the Formation home until it records the last reply. In both names each capital letter becomes `~` followed by its lowercase form, so case-distinct IDs stay independent. The kernel releases the lock if the run dies. While a run holds the lock with a request pending, `roster retire`, `unit retire` and the company and mode changes that retire that seat refuse with `start_in_flight`, so no host session starts for a seat after it retires; retry once the run ends. An overlapping run sends nothing for that seat and leaves the token intact. Ordinary pickup of an already verified occupant reports `online` even during a rename, with no contention reason or action. Other overlaps, including every contended replacement, return `outcome: uncertain` and `reason: start_in_flight`. The `action` gives retry instructions and identifies the holder when available. For a handoff, recheck the occupant generation after the other run finishes and retry with `--replace --generation <n>` only if the handoff is still needed.

A seat a session joined by hand is checked with the adapter by its session ID: an unrecognized session (or a different session ID) causes `group start` to return `outcome: failed` (`reason: unverified_session`) and persist a `failed` start, never `online`, while the separate staffing view (`group add` / `group apply`) still shows that bound seat as `joined`. If the adapter cannot answer the check, `group start` releases the start back to `planned` and returns `outcome: joined`. If a run is interrupted during the check, the next `group start` finds the seat `starting`; when the adapter reports no session for the stored token, it checks the joined session ID again and launches nothing, so only `--replace` changes the occupant. With no adapter for a provider on a planned (non-`starting`) seat, or an adapter that cannot start sessions, the seat stays a pending manual start that names its `mail join`. While a start is pending, `mail join` refuses another session with `start_pending`; an online seat refuses any other session with `seat_occupied`. The same `seat_occupied` refusal applies after a failed host replacement when the verified incumbent still holds the seat at the recorded generation: `mail join` refuses another session or an unbound caller, while the incumbent itself can rejoin without changing its generation. A failed initial pickup with no verified occupant leaves the seat joinable by `mail join`. Each online seat's chat is renamed to its live brief title with exactly one `[<group>]` prefix; a host that cannot rename is reported once per occupant in `notices`, and headless sessions need no title. Only the colonel's session or the general starts seats.

Add `--replace --generation <n>` with one `--seat` to hand that seat to a new session. Only the seat's own session, the colonel or the general hands it off, against the occupant generation they read (`handoff_unauthorized`, `stale_seat_generation`). The adapter starts the successor in the seat's workspace, and the successor's binding replaces the old session at the next generation in one transaction: the seat, its roster entry and its history (both occupants) remain, while the replaced session can no longer write, deliver hooks or join the seat again.

A rejected late reply creates no binding. The JSON batch still succeeds (exit 0) and returns a failed seat entry (`outcome: failed`) with the failure detail in `action`. Read its `reason` in this order.

1. Identity checks come first. A wrong provider, model or effort, or an invalid session ID, yields `provider_mismatch`, `model_mismatch`, `effort_mismatch` or `unverified_session` respectively.
2. For a verified reply, a missing start, superseded token or changed start state yields `stale_seat_start`.
3. For a still-current token, a changed or removed launch assignment yields `assignment_changed`. Restoring the original values still advances the assignment revision.
4. A stale occupant generation at binding yields `stale_seat_start`.

Without an adapter (unless a `starting` request is still awaiting reconciliation, which stays `uncertain` with `reason: host_adapter_missing` and keeps its token) the handoff becomes a pending manual start for the replacement session's `mail join`. Pickup and replacement read identity and generation from `formation.sqlite3` only, and create no seat folder or session pointer; the only file they add is each handled seat's start lock, which stays in place.

An adapter takes one request per run and prints one JSON object on standard output, exiting 0; any other exit or output is treated as an unknown outcome. It receives only `PATH`, `HOME`, `TMPDIR`, `XDG_RUNTIME_DIR`, `FORMATION_HOME`, `CODEX_HOME` and `CLAUDE_CONFIG_DIR`.

| Request | Arguments | Replies |
| --- | --- | --- |
| `start` | `--group`, `--seat`, `--rank`, `--provider`, `--token`, and when set `--model`, `--effort`, `--workspace`, `--title`, `--replaces-generation` | `{"session_id", "provider", "model", "effort", "headless"}` for the session it started; `{"refused": "<reason>", "message"}`; `{"unsupported": true}` |
| `status` | `--group`, `--seat`, `--token`, and `--session` for a joined seat | the session's identity as for `start`, or `{"session_id": null}` when it started none |
| `rename` | `--group`, `--seat`, `--session`, `--title` | `{"renamed": true}` or `{"unsupported": true}` |

Duties live in one file you edit directly: `duty.toml` in the Formation home (`~/.formation`, or `$FORMATION_HOME`). `formation init` creates [the example duty file](../examples/duty.toml) there only when no file exists, and never replaces yours.

`[duty.global]` is required; add a table for any full rank name. Each table may set `starting`, `during` and `closing` text. A rank receives the global text once, then its own addition. Blank or absent text adds nothing, and a blank rank field never cancels a global instruction.

```sh
formation duty check            # validate the whole file offline
formation duty list             # every instruction with its source scope and phase
formation duty show global      # shared text only
formation duty show lieutenant  # global text, then the lieutenant's addition
```

These offline commands need no group, session or database, refuse `--group`, and change nothing. `duty check --json` returns the exact text and its `sha256:` digest, the form a new group pins. Unknown scopes (such as `lt` or `aide`), unknown phases (such as `ending`), non-string values and duplicate keys are refused with `invalid_duty`, naming the line and the expected spelling. Duty text is inert: Formation never runs it, and it grants no authority, waiver or permission to message.

Use `--assigned` to read the group’s pinned instructions even after editing or deleting the file. Check the seat’s generation before recording a phase. A replacement starts with no verified phases. Earlier entries keep their original generation, digest and author.

```sh
formation --cli-version 2 duty list --assigned --group g-23
formation --cli-version 2 duty show orbit-lt --assigned --group g-23
formation --cli-version 2 duty report orbit-lt --group g-23 --generation 1 --phase during --evidence-file checks.txt --reason "Checks passed"
formation --cli-version 2 duty verify orbit-lt --group g-23 --generation 1 --phase during --reason "Reviewed stored log"
```

The joined owner files a report or duty handoff with `--evidence-file PATH` or an existing `--artifact ID`. A different joined seat runs the verification command, which rechecks the latest report’s stored bytes. Use `block` to record a blocker or `handoff` with `--to <joined-seat>` to name a recipient. The direct commander can `waive` a phase. Each requires the seat, generation, phase and reason. Only a successful independent verification counts as verified. A later event on that phase supersedes the verdict.

Under `--cli-version 1` (the default), bare `formation roster list` and legacy room/card commands keep their legacy output, and `formation mail join` writes to the legacy per-room adapter (`rooms/<room>/inbox.sqlite3`, `rooms/<room>/seats/<seat>`, and `sessions/<session>` pointer files), returning `seat_dir` in JSON and `Seat folder:` in human output.

Under `--cli-version 2`, `formation roster` manages individual seats and group-scoped live briefs in `formation.sqlite3` (`add`, `list`, `show`, `update`, `retire`) without creating per-seat folders or room files. `roster list` defaults to seats across all versioned groups from a terminal without an agent session when no group is selected, while `group list` lists shifts. Use `--group` to select one group and `--rank`, `--unit` or `--active true|false` to filter seats. The default includes active and retired seats. Offline seats remain active. An agent session can list seats in its joined group, and the explicit `--all-groups` flag remains available from a terminal without an agent session.

A closed legacy group reads the same way: `roster list --group <name>` lists its seats under their original ranks, and `roster show <seat> --group <name>` prints a seat's lines, marking each one a seat filed with `[filed]`. `mail inbox`, `who`, `log` and `sent`, and the `request`, `grant`, `rule` and `watch` lists, read it too. A seat that joined without being on a roster is listed as `unlisted`. No reader changes a file in the group, and every write refuses with `room_closed`.

The `roster show <seat>` command looks up one exact seat ID (refusing repeatable rank names with `ambiguous_rank_lookup`) and returns one live brief within the 8 KiB filed-text budget with exactly one `[<group>]` title prefix and live grant, rule and pinned-duty references; `roster update <seat>` applies partial assignment and brief edits preserving omitted fields; `roster retire <seat> --confirm` requires confirmation and refuses occupied obligations (`seat_obligations`) while reserving the retired ID against reuse (`seat_retired`) and preserving historical evidence, occupant generations and artifact attribution. Identical seat IDs in different groups remain isolated. Legacy-only `roster check`, `roster apply`, `roster close`, `roster list --status` and `card *` remain refused under `--cli-version 2` (`unsupported_cli_version_action`). Root help hides `card` in v2, where the live brief is part of `roster`. The v2-only `roster add`, `roster update`, `roster retire` and seat filters are refused under `--cli-version 1`. `formation mail join` under `--cli-version 2` registers seats in `formation.sqlite3` with indexed host-session routing and monotonic occupant generations: it returns `group`, `seat`, `generation`, `rebound`, and `replaced_session` without `seat_dir` (and no `Seat folder:` line in human output), and creates no `rooms/`, `seats/`, or `sessions/` files or locks. During coexistence, group names are reserved across both stores and conflicting session routes are refused. The preserved commands (`status`, `mail`, `watch`, `grant`, `house`, `rule`, `request`, `hook`, `init`, `update`, `completions`) still run, but only the group-targeting ones (`status`, `mail`, `watch`, `grant`, `house load`, `rule`, `request`) accept `--group` and `FORMATION_GROUP`; they continue to accept legacy `--room`, positional `ROOM`, and `FORMATION_ROOM` with deprecation warnings on stderr while leaving stdout machine payloads intact. `hook`, `init`, `update`, `completions`, and `house check` accept `--cli-version 2` without a group selector and refuse `--group` with `group_not_supported` (`hook` refuses with `hook_usage`).

Room-scoped commands still accept a trailing room name or path after their existing positional operands,
for example `formation mail inbox g-21`, `formation mail show 42 g-21`,
`formation mail send captain g-21 --id note-1 --body ready`, and
`formation watch add ci g-21 -- ./check.sh`. The room precedes `--`; everything after it is
literal command input. `--room NAME|PATH` and `--group NAME|PATH` cannot be combined with each other or with a
positional room. `formation roster apply` requires one explicit `--group NAME|PATH`, `--room NAME|PATH`, or `ROOM`,
even in a joined session or with `FORMATION_GROUP` or `FORMATION_ROOM`; `roster show` accepts either or neither.
A single positional to `formation mail join` is always the seat: to discover the seat while
selecting a group use `formation mail join --group g-21` (or `--room g-21`). A named seat can use
`formation mail join captain g-21`. From a terminal, `formation mail join <seat>` with no selector joins the sole
active room; with none active it refuses and says to pass `--room NAME|PATH`, which also creates the room. Under
`--cli-version 2`, `mail join` instead takes the ID of an existing group in `formation.sqlite3` (`--group <group-id>`);
an unknown ID is refused with `group_not_found` and creates nothing, because only `group add` opens a group. A directory
path is refused with `invalid_group_id`. `request carry --from SOURCE` selects the
destination with `--group`, `--room`, or trailing `ROOM`; `--from` remains the source. Selection affects the invocation and does not change
the session binding, except that `mail join` intentionally binds its session.

### Switching platoon modes

The colonel or general requests a handoff with
`formation --cli-version 2 unit update scribe --mode attack --group g-23 --json`.
Repeat it to inspect the checkpoint. Keep the old owner in charge until acceptance.
Coordinate with any standing resident. Have the external owner fence new pickups,
verify the full task inventory and reserve the selected tasks against drain admission.
Stage a disjoint receiving squad with `unit add squad` and bind its sergeant.
The lieutenant stays bound and owns both attention and CI coverage.

The colonel or general adds `--receipt <revision>` to the same command and supplies
the verified inventory on stdin. For example, after a worker hands off a candidate:

```json
{
  "attention_owner": "scribe-lt",
  "attention_watch": "attention-read-42",
  "ci_watch": "ci-read-42",
  "receiver": "scribe-sgt-1",
  "drain_idle": false,
  "admission_fence": "transition-42",
  "tasks": [{
    "id": "docs",
    "owner": "worker",
    "worktree": "docs",
    "running": false,
    "handoff": "worker-finished-42",
    "holds": ["operator", "docs-reservation"],
    "reservation": "docs-reservation",
    "candidate": {
      "branch": "fix-docs", "head": "abc123", "checks": "CI pending",
      "next_action": "verify CI and review the existing PR"
    }
  }]
}
```

Use an empty task list only after verifying an empty scope. Omit `candidate`
when absent. A running claim or missing handoff keeps the original owner.
For `--mode defend`, use the lieutenant as receiver and reconcile squad obligations.
Record `drain_idle` as you observe it. `true` adds a blocker and refuses acceptance,
because nobody would be working the backlog. Have the drain's external operator
resolve it, then send a new receipt. Never record `false` to clear the blocker. Include `helper_results` mapping each
active private ID to its verified pickup summary. Refresh the receipt after a
receiver or lieutenant replacement.
Resubmit receipts at the current revision after resolving blockers.
The receiving seat inspects the same command, then adds `--accept <revision>`
for that inventory. Acceptance publishes the mode and retires outgoing squads
on defense. Ask the external owner to release only the returned `release_holds`.
Formation records owner attestations and never starts or resumes a drain.

## Local inbox

Seats talk through a mailbox per room on your machine. **Hooks** (client steps that run between turns) deliver mail into each agent chat, so agents rarely read it by hand.

You only receive mail the chief sends you, plus request notices queued for you. Other seats reach you through a request, which appears in your inbox and in `formation request list`.

```sh
formation mail inbox
formation mail send 0-chief --id hold-1 --body 'Hold the canon tag until I say so'
formation mail log --threads
formation mail show 42
```

In a shift split into **divisions** (multiple chiefs), address that division's chief, such as `0-chief-core`. `formation mail send` requires the exact joined seat name and has no `chief` alias.

Each message is stored with a numeric **receipt** (such as `42` above). Use `--id` with a fresh identifier per new message, and reuse the same ID if you retry a send.

## Requests and authority

A **request** is a decision a seat needs: a one-sentence ask, two to four options and a recommendation. List requests waiting on you, inspect one and record your answer:

```sh
formation request list --waiting admiral
formation request show <request>
formation request settle <request> --option b --note 'Keep them separate'
```

You can also answer in chat. The chief then records your answer with where you gave it.

Each decision belongs to an **authority class** in the built-in catalog: captains ship and land (and repair where there is no sergeant), sergeants repair, and the chief staffs. Design, breaking changes, direction, releases and operator actions stay yours. `override` belongs to nobody until granted, and `credentials` and `grant` are never delegated.

To widen authority for the day, add a **grant** (and list or revoke active grants by ID):

```sh
formation grant add --to chief --class operator --workspace all
formation grant list
formation grant revoke 3
```

Here `--to` accepts a rank (such as `chief` or `captain`) or a specific seat name from the applied roster. A grant or withhold `--workspace` must be `all` (exact case, the default when omitted) or a workspace some seat is assigned through `workspace` or `workspaces`; any other well-formed name, including the `ALL` case slip, is refused with `unknown_workspace` and stores nothing.

`grant add`, `withhold`, `revoke` and `check` print a readable result on a terminal or with `FORMATION_FORMAT=human`. Pass `--json` or set `FORMATION_FORMAT=json` for JSON; automatic output through a pipe also keeps the JSON object. The flag takes precedence over the environment.

Any joined seat may record a grant or withhold you gave it, but only the room's **opening chief** (the chief that applied the roster, or the sole chief) or you from a terminal revoke one. The same holds for replacing the roster, loading the house catalog, closing the room and carrying requests over; anyone else is refused with `opening_chief_required`.

### Multi-workspace and cross-division requests

A request's target workspace (`--workspace`) defaults to the asker's own workspace (its first assigned one when it has several), or `all` when the asker has none. Any workspace a seat is assigned, through `workspace` or `workspaces`, is a known workspace. On `formation request open`, repeat `--binds <workspace>` for each workspace the decision binds; without `--binds`, it binds the target workspace.

A delegated settlement (a seat's `request settle`) requires a covering grant in every bound workspace, or it refuses with `not_authorized`.

When a request binds workspaces across two divisions, no chief reaches both. It opens to the asker's holder: its chief for a captain, advisor or aide, or the seat it reports to otherwise, such as the captain a lieutenant reports to. Each holder passes it up its `reports_to` chain, and a chief with no parent passes it to you. Before that final pass, each other bound chief runs `formation request advise`, so every chief's recommendation is on the record when it reaches you.

Settling mails each joined seat among the asker, the captain of every bound workspace and the chief of every bound division, once each, with the request ID on the envelope. Unjoined seats are skipped, and no chief needs to relay a settlement by hand.

- **Reading bindings:** `request show` prints a `binds` line when more than one workspace is bound or when the sole bound workspace differs from the target workspace. `--json` always includes `binds`.
- **Multi-workspace authority records:** When a delegated settlement covers several bound workspaces, `request show` prints an `authority <workspace>: grant <id>|catalog, limit …` line for each in workspace order.
- **JSON authority fields:** A delegated settlement covering several bound workspaces carries `settlement.workspaces` as `[{workspace, grant_id, limit}]`, where `null` `grant_id` means a catalog default. The settlement's own `grant_id` is the lowest ID among them, and its `limit` joins distinct limits with `; `. Single-workspace, admiral and older settlements omit `workspaces`.
- **Admiral settlements:** The admiral's decision is not delegated, so no grant is checked. A terminal `request settle` by the admiral, or `request settle --admiral --source <where>` from a joined seat's chat, records the admiral as the decider: `by admiral`, `(grant admiral)`, with `grant_id` and `limit` null.
- **Admiral authority records:** Neither form prints `authority` lines or carries `settlement.workspaces`, even with several bound workspaces; `request show` still prints `binds`. A terminal settlement shows `(from a terminal)`. The chat form keeps its `--source` text and names the seat that entered it, which needs no grant.
- **Room-wide binding (`all`):** A binding of `all` (explicit, defaulted or older) cannot be settled by a seat and refuses with `room_wide_binding`. Ask the admiral to settle it, or open a new request naming each concrete workspace. Existing requests stay readable for the admiral to settle.

### Follow-up requests on a record

`formation request open` checks its `--record` text against standing rulings (settled requests whose settlements were not overturned by a reopen). When a ruling stands, it exits `1` with `ruling_exists` and prints the newest ruling with who settled it, the option and when.

To open a follow-up anyway, repeat `open` with `--after <request>`, naming the exact request ID the refusal printed. Any other `--after` value refuses with `ruling_exists`, and passing `--after` when no ruling stands refuses with `invalid_after`.

- **Opening and settling together:** `--settle` does not bypass this check and requires `--after` too when a ruling stands.
- **Record match:** Before matching, Formation trims leading and trailing whitespace from `--record` and compares the result with the stored record text. A different record text after trimming does not match; rulings under another record, or chat answers not yet recorded, are not matched.
- **Audit log:** A successful open records the request ID `--after` named. A refused open records only that a value was supplied.

### Filtering and carrying requests

`formation request list` puts `--blocking` requests (those holding up the asker's work) first, newest first within each group. In a room with one chief, there is no `CHIEF` column and `--chief` names that chief.

When a room has more than one chief, `request list` adds a `CHIEF` column after `HOLDER` showing the chief of the asker's division from the roster. `--chief <seat>` filters to that chief's division and combines with `--waiting`, `--settled-by` and `--since`; an unplaced asker shows `-`.

```sh
formation request list --waiting admiral --chief 0-chief-web
```

`formation request carry --from <room>` copies open requests from an earlier room into the new room, keeping each ID and history. It runs as the admiral from a terminal, as the opening chief from one session holding each room's opening-chief seat by its local binding there (the seat names may differ), or from a no-session script with a nonreserved `--as <seat>` naming an opening chief joined to both rooms. Each room judges the caller by its own records, so the caller must hold room authority in both the room carried from and the room carried into: the admiral, or the opening chief joined to that room.

For a no-session script without a terminal, pass the destination with `--room <destination-room>` or set `FORMATION_ROOM` to the destination. Its nonreserved `--as <seat>` value must name an opening chief joined to both rooms:

```sh
formation request carry --from <source-room> --room <destination-room> --as <seat>
```

A session is judged by its recorded binding in each room: a session with no seat in a room, or another seat there, is refused. Inside a session the recorded bindings decide and a valid nonreserved `--as` does not replace them — even naming the chief, it changes no binding — while an invalid seat name or `--as admiral` there is refused during argument validation before room authority is checked. With no session, a nonreserved explicit `--as <seat>` is judged in each room and must name the opening chief joined to both. On a terminal, `--as admiral` is equivalent to omitting `--as`, so the caller is the admiral.

| Request in earlier room | What `request carry` does |
| --- | --- |
| Settled | Skips it |
| Held by `admiral`, or by a seat on the new roster | Keeps the holder |
| Holder missing from new roster; asker still on it | Routes to the asker's division chief: the sole chief in a one-chief room, otherwise the asker itself when it is a chief, otherwise the chief above it |
| Holder missing; asker gone, or not a chief and no chief above it | Routes to `admiral` and puts a notice in your inbox |

A closed room is read-only for requests. `request open`, `advise`, `settle` (from a seat or the terminal), `pass` and `reopen` refuse there with `room_closed` and store and mail nothing. Closing a room settles none of its requests: the ones still open stay open in its record, and `request carry --from <closed room>` copies them into the next open room. `request list` and `request show` still read a closed room. A carry into a closed room refuses with `room_closed` and writes nothing.

### Multi-chief reach

A room's sole chief settles its grants in every workspace. When a room has more than one chief, each chief settles only inside its **reach**: every workspace assigned (`workspace` or `workspaces`) to the seats whose `reports_to` chain leads to it.

This limit applies to grants to the `chief` rank (`all` or one workspace), grants to one chief's seat, and the `staffing` catalog default. No chief settles in a workspace where nobody is staffed beneath it; that decision stays yours.

`formation grant list --seat <chief>` lists the workspaces in that chief's reach (a sole chief shows `all`), and `formation grant check` refuses workspaces outside it. Captains and the seats beneath them are unchanged.

```sh
formation grant check --seat 0-chief-core --class staffing --workspace site   # refused: site belongs to another chief
```

### Platoon-command groups (version 2)

Version 2 groups stored in `formation.sqlite3` run mail, request and grant operations in group-scoped transactions keyed by `(group_id, ...)` so identical seat, request, receipt, grant or rule IDs in different groups never leak authority, delivery, acknowledgments or rule history.

- **Operator identity and direct answers:** The reserved operator identity is `general` (and `--general` aliases `--admiral` on `request settle` and `request reopen`). Only the `colonel` initiates mail or escalates unresolved requests to `general`. Another seat may reply in place only with `formation mail send general --re <receipt>` referencing a direct, non-request question `general` sent to that seat in the same group; every other send to `general` refuses with `general_via_colonel`.
- **Escalation and advice:** Requests route strictly along `sergeant → lieutenant → optional captain → colonel → general` and `major → colonel → general` (see the [tested request routing table](design/delegated-authority/2_design.md#request-routing-table)). `request advise` appends advice without changing the holder.
- **Defaults, reach and refusals:** Built-in defaults are `repair` for `sergeant` (or `lieutenant` where no sergeant is staffed), `ship` and `land` for `lieutenant`, and `staffing` for `colonel`. A `captain` or `major` holds no catalog defaults and settles only under an explicit grant rechecked against current reach, limits and withholds. A `captain`'s reach is strictly the workspaces of platoons currently reporting to it: moving a platoon out immediately revokes former-parent settlement and pass authority (`not_authorized`). `private` holds no seat, mailbox or grant (`private_no_seat`), and unbound, retired, stale-generation, cross-group or `--as`-mismatched sessions refuse with `unauthorized_session`.
- **Cross-group carry:** Carrying open requests into a version 2 group requires both explicit named endpoints (`formation request carry --from <source> --group <destination>`), refusing omitted destination (`carry_endpoints_required`) or identical endpoints (`invalid_transfer`). Carry never transfers source grants and reassigns former-parent holders to the destination colonel or `general`.

### Grant lists and precedence

Every `grant list` form uses the flags below to ask either what is entered or who settles what. In the grouped view, a grant entered for `all` reads `all` on every seat it reaches; the seat-only view shows the workspace each seat settles it in instead. [JSON fields](#json-fields-for-grant-lists) names the workspace field each form gives.

| Command | What it shows |
| --- | --- |
| `formation grant list` | Every active day grant or **withhold** (an explicit removal of authority). A day grant ends when the room closes: a closed room still lists it, but it no longer authorizes |
| `formation grant list --seat <seat>` | Briefing view of what one seat settles and what is withheld |
| `formation grant list --class <class>` | Every seat that settles or is withheld `<class>`, and under which entry |
| `formation grant list --by class` | Every authority class, with the seats that settle it |
| `formation grant list --by workspace --workspace <ws>` | Winners for `<ws>`, grouped by entered workspace |
| `formation grant list --by rank --origin room` | Room-only day winners, grouped by rank |
| `formation grant list --by seat --seat <seat> --json` | One seat's winners grouped by seat, as JSON |

Each row gives the seat, its rank, the workspace the grant was entered for, where it came from (`catalog`, `grant <id>` or `withhold <id>`), its origin and any limit. Grouped by class, classes nobody settles still show with their default holder unless `--seat`, `--rank`, `--workspace` or `--origin` narrows the view (`--class` keeps its group).

With `--workspace`, each seat shows one line per class: the winner `grant check` selects for that workspace. `--origin` filters those winners, so an overridden entry never appears as effective.

Precedence picks the winner in this order (highest priority first):

| Order | Rule |
| --- | --- |
| 1 | A seat-specific entry beats a rank entry |
| 2 | A named-workspace entry beats `all` |
| 3 | Origin layer: room day entry beats house catalog, which beats catalog default |
| 4 | More recent entry beats an earlier entry |
| 5 | Tie-breaker at the same timestamp: a withhold beats a grant |

Because seat beats rank before workspace beats `all`, a seat-wide `all` grant to `site-0-capt` for `operator` beats a rank withhold for `captain` in `site`. `grant list --workspace site --seat site-0-capt --class operator` therefore shows only the `all` grant with workspace `all`.

### Output modes for grants

Every form of `formation grant list` follows one output mode across stdout and stderr.

| Mode | Nonempty success | Empty list | Refusal after argument parsing |
| --- | --- | --- | --- |
| `--json` or `FORMATION_FORMAT=json` | JSON on stdout | Empty JSON document on stdout, diagnostic on stderr | JSON on stderr |
| Automatic (`FORMATION_FORMAT=auto` or unset), terminal | Table on stdout | Empty stdout, diagnostic on stderr | Plain text on stderr |
| Automatic (`FORMATION_FORMAT=auto` or unset), piped | Table on stdout | Empty stdout, diagnostic on stderr | JSON on stderr |
| `FORMATION_FORMAT=human` | Table on stdout | Empty stdout, diagnostic on stderr | Plain text on stderr (even piped) |

In JSON mode an empty result is still a document. Every form writes the diagnostic to stderr and the document to stdout, so a script that parses stdout gets an empty document and finds the message on stderr.

### JSON fields for grant lists

A grant's **recorded** workspace is the one it was entered for (a catalog default has no entry, so it reads the workspace it applies in). Its **effective** workspace is the one the seat settles it in. The three forms put these in different JSON fields:

| Form | Entries | Entry `workspace` | Other workspace fields |
| --- | --- | --- | --- |
| No option (`formation grant list`) | `grants` | Recorded | None |
| Seat only (`--seat <seat>`, with no other option) | `settles` and `withheld` | Effective | Top-level `workspace`: the seat's roster workspace |
| Grouped (`--by`, or `--class`, `--workspace`, `--rank` or `--origin`, with or without `--seat`) | `groups[].entries` | Recorded | `applies_in`: effective; `seat_workspace`: the seat's roster workspace |

`applies_in` appears only on grouped entries. A grant entered for `all` reads `all` in the grouped `workspace`, but the seat-only `workspace` can show the seat's own workspace instead. A script that needs the recorded workspace for one seat should use the grouped form, such as `--seat <seat> --class <class>`.

### Standing restrictions and house rules

House files use TOML or JSON. Version 1 is the legacy grants format: it holds standing withholds and may add authority classes. Version 2 first accepts declared subjects and standing rules. Version 3 has the same shape as version 2; its former `procedure_steps` and `procedures` sections are refused with `invalid_grants_file`. Your [house file](first-shift.md#the-house-file) (your prose preferences document) may point to the catalog. You approve changes to it as a diff; the chief never adds standing entries by command. Rules describe how a seat works and grant no authority.

All versions reject positive grants and rank holders on custom classes with
`standing_grant_removed`. Remove positive entries, change custom holders to
`admiral` or `nobody`, and keep withholds. Use `formation grant add` only for
explicit day grants. Back up the room and upgrade all clients together. Existing
standing grants stop authorizing actions immediately. The first write upgrades
to schema 32 and retires those grants without deleting their history.

A small version 2 TOML catalog looks like this:

```toml
version = 2

[[grants]]
effect = "withhold"
to = "chief"
class = "release"
source = "example direction"

[[subjects]]
name = "reviews"
covers = "Reviewing changes"

[[rules]]
id = "review-changes"
rule = "Review changes before release."
to = ["chief"]
workspace = ["site"]
about = ["reviews"]
source = "example direction"
```

Check a house catalog offline or load it into a room from a terminal (or as the opening chief):

```sh
formation house check < catalog.toml
formation house load --room <room> < catalog.toml
formation rule list --seat 0-chief
```

Loading into a room refuses with `room_closed` after the room closes.
`formation house check` remains available because it only checks the catalog offline.

## Seat cards

A **seat card** prints a seat's current briefing from the room's applied roster, grants and rules, plus any lines filed for that seat. Read any seat's card before joining or returning to a session:

```sh
formation card show orbit-0-capt --room g-15
formation card show orbit-0-capt --json
```

The room comes from `--room`, the joined session, or the sole active room for a terminal call. An older roster or an empty card prints a note on stderr.

Apply a version 3 roster so cards include the skill and house rules paths, crews and repository details. A seat may also declare an optional non-empty `workspaces` list alongside `workspace` (the ordered, deduplicated union with `workspace` first) when one seat covers multiple workspaces; house rules, grant reach, rule lists and request routing all treat each of them as that seat's workspace. Routes are stored on apply for both versions 2 and 3; they describe intended recipients and grant no authority.

### Filing lines on a card

You can file lines for any seat below you on the roster's `reports_to` chain. A terminal admiral can file for any seat:

```sh
formation card set orbit-0-capt --room g-15 <<'EOF'
title: orbit-0-capt: Orbit delivery
handoff: the review queue is clear
order: watch the next drain
EOF
printf 'handoff:\n' | formation card set orbit-0-capt --room g-15
```

- **Labels:** At most 24 characters, using lowercase ASCII letters and single spaces between words. Supply one `label: text` pair per line.
- **Partial updates:** Supplying an empty value removes that line; omitted lines keep their values.
- **Limits:** Each update is atomic, accepting up to 64 KiB on stdin and 8 KiB of filed text after the update.
- **Reserved labels:** Room labels (`skill`, `house rules`, `group / room`, `record`, `crew`, `model`, `workspace`, `repo`, `reports to`, `may message`, `commands`, `settles`, `rules` and `home`) are read from the room and refused by `card set`.
- **Change notice:** Updating a joined seat's card stores one mail notice naming the changed labels. Use `formation card set --json` to see which labels changed and whether a notice was stored.

## Verification artifacts

Version 2 groups store shift evidence metadata in `formation.sqlite3` and private file copies under `<home>/groups/<group>/artifacts/<artifact-id>/<file-name>`, created lazily on the first file-backed save. Duty reporting, group handoff and close prepare the evidence they consume. Existing IDs
remain usable through those workflows. Each workflow verifies the evidence it requires.

Back up `formation.sqlite3` and `groups/*/artifacts/` together with `HomeStore::backup_home`.
Restore into an empty private directory with `HomeStore::restore_home`. Keep the original
until the restored files have been verified. Verify restricted external references in their
authorized store.

## Watching

A **watch** is a small script that a **watch reader** runs on a timer. When the script reports something new, the reader mails it to a seat. Captains set up watches for CI and the Orbit board.

`formation status` shows whether a reader is live and how many watches are on. Pass `--room <name>` (or set `FORMATION_ROOM`); a terminal admiral can also use the sole active room by default. From a terminal, the admiral may run `list`, `check`, `stop`, and `remove` with `--to <seat>`. The admiral must use a joined seat for `add`, `pause`, `resume`, `run`, and `wait`; these verbs and `remove` without `--to` refuse with `seat_required`. For example:

```sh
formation watch list --room <name> --as 0-chief
```

When using `--as`, supply an exact joined seat name such as `0-chief`; there is no `chief` alias.

- **A watch for the admiral:** Only a seat holding the chief's rank in an applied roster may add or replace a watch addressed to `admiral` (`formation watch add --to admiral`). Without an applied roster it refuses with `no_roster`; with one applied, any other joined seat refuses with `admiral_via_chief` and should open a request with `formation request open` instead. From a terminal, you can still remove such a watch with an explicit `--to admiral`.
- **Failed probes:** The `RESULT` column prints `read failed` when a probe breaks, and the seat the watch reports to gets one mail about it.
- **Stopped reader:** If watches are on and no reader is running, the reporting seat and the seat that added the watch each get one notice. Ask a live seat to start `formation watch run` in a background shell.
- **Shift close:** Before close, capture `formation watch list --json`, run `formation watch stop`, then remove each watch with `formation watch remove <name> --to <seat>`. A nonempty watch set refuses `roster close` with `watches_active`; reader and standby leases alone do not.
- **Partial attention reads:** When just Orbit's CI source is unavailable, a read with usable items delivers them alongside an incomplete CI notice. `watch list` shows `partial` and `watch check` includes a JSON `warning`. Unseen fingerprints stay remembered until complete reads confirm absence. The separate CI watch keeps polling independently.
- **Closed room:** Nothing is delivered from it. `formation watch add`, `pause`, `resume`, `remove`, `stop`, `run` and `wait` refuse with `room_closed`. `watch list` and `watch check` remain available.

### Version 2 groups

The same watch commands work on a version 2 group, selected by the joined session's seat or with `--group <name>` (for example `formation watch list --group <name>`). The watch set, the reader lease and the remembered fingerprints live in the group's records in `formation.sqlite3`, so nothing is shared between groups and no room directory appears. A session from another group, an unbound session and a replaced session are refused before any command runs.

- **A watch for the general:** The operator is `general`, not `admiral`. Only the active seat holding the colonel's rank in the applied roster may add or replace a watch addressed to `general` (`formation watch add --to general`): without an applied roster it refuses with `no_roster`, and any other joined seat refuses with `general_via_colonel` and should open a request with `formation request open` instead. The check runs again at each delivery. `--to admiral` refuses with `reserved_seat`, because `admiral` is not a seat in a version 2 group.
- **One occupant per reader:** A reader, standby or wait belongs to the one session occupying its seat. When that seat is handed to another session or retired, the reader, standby or wait ends with `unauthorized_session` and delivers nothing more; the new occupant starts its own reader.
- **Closed group:** Closing the group ends its reader and standbys normally, and the closed group takes no new watches. Which refusal a watch command gets depends on the caller. A session that held a seat before the close has no route into the group any more, so with `--group` naming it, its watch commands refuse with `unauthorized_session` before any mutation runs, the same as a handed-off occupant. A caller with no agent session that names its seat with `--as`, or the general from a terminal, passes that check and reaches the closed group's own guard, which refuses its watch mutations with `group_state`.

## Hooks

Hooks deliver mail into each chat on your next message and, where supported, while an agent is idle. `formation init` installs them, and they do nothing in a chat that has not joined a room or group. Hooks resolve indexed host-session routes from `formation.sqlite3` (verifying the seat binding, occupant generation, and open group lifecycle on each step) and read legacy `sessions/<session>` pointer files only for verified pre-cutover legacy rooms; stale or ambiguous routes never deliver.

Each installed hook runs `formation hook --provider <client> --event <event>` and names no `--cli-version`, `--group` or room. The session ID in the client's hook input is the only identity a hook uses, never a chat title, an environment variable or an earlier delivery, and that session's own binding selects the contract: a seat joined under `--cli-version 2` is reached through its group in `formation.sqlite3`, and a seat joined to a legacy room keeps its original room route. One installed hook therefore serves both kinds of session during the transition, and running it with `--cli-version 1` or `2` reaches the same seat. A versioned group needs no seat folder or group directory: hooks read the seat, its mail and its watch notices from group records. A hook never binds a session or creates the Formation home. Binding is the work of a join (`mail join`) or a host pickup (`group start`), never of a hook. The home directory is scaffolded by `formation init`, which creates it with `rooms/` and `sessions/` directories and, when no duty file exists yet, the example duty file, but records no session or seat binding and creates no home database. `formation.sqlite3` is produced when a planned group is opened (`group add`, before any join or pickup); a join or a host pickup binds into that database and never creates it.

A Codex wake is claimed only for the recipient seat's current binding in the sender's group, after a hook from that Codex session marks it idle. Codex never wakes a same-named seat in another group or any Claude Code or Antigravity session. Replacement or retirement before the claim prevents a wake to the former occupant. Eligibility is checked at claim time against the current binding, including its Codex provider and idle state.

A version 2 claim checks the current generation and session route. A legacy claim checks the current room and session binding, with no generation key.

If handoff or retirement commits after a wake claim but before queuing, Formation makes one best-effort queue attempt to the claimed session, which belongs to the former occupant. The attempt can fail to start, time out, or return an unsuccessful result, so the wake may not reach that session.

When the queue attempt succeeds, the former occupant gets only the fixed generic wake notification, which carries no mail. Route verification on that session's next hook still prevents mail delivery for the seat. Either way, the mail stays stored; queue success or failure does not consume it, and eligibility for later hook delivery is independent of the attempt.

When a hook or send must resolve a session route and `formation.sqlite3` exists but cannot be read, it fails closed with `mail_database`. Nothing is delivered or woken, and Formation never falls back to a legacy pointer for that lookup, even for a legacy room, because the database might hold a newer route. Repair or restore the database.

These cases fail before route lookup:

| Pre-lookup condition | Result |
| --- | --- |
| Stdin is unreadable | Fails with `hook_stdin` before JSON decoding. |
| Stdin exceeds 1 MiB | Fails with `hook_input_too_large` before JSON decoding. |
| Malformed JSON, non-object payload, or missing required session field | Fails with `hook_input`. |

A Claude Code or Codex subagent hook with `agent_id` resolves no route, so it is a successful no-op even when the database is unreadable. Antigravity ignores `agent_id`, requires a string `conversationId`, and routes through that conversation like any other host session.

| Client | When mail is delivered | Idle behavior |
| --- | --- | --- |
| Claude Code | On prompt submit (`UserPromptSubmit`) and idle `Stop` | Holds up to 55 minutes and wakes when mail arrives; later mail waits for your next message |
| Codex | On prompt submit (`UserPromptSubmit`) and `Stop` | Queues a wake for an idle chat (qualified only on the tested desktop build) |
| Antigravity | On prompt submit (`PreInvocation`) and `Stop` | No idle wake; mail waits for the next turn or stop |

If `formation` is absent from `PATH`, both installed hooks for Claude Code and Codex exit successfully without writing to stdout. This is an intentional no-op: [Claude Code treats blank output with exit 0 as success](https://code.claude.com/docs/en/hooks#exit-code-0), and [Codex treats exit 0 with no output as success and continues](https://developers.openai.com/codex/hooks). Codex's `Stop` event expects JSON when a hook returns output, but no output is a valid success; `{}` is not required.

Each delivery opens with one line saying that a message is a request, never approval. Each message then starts with a header line that Formation writes: `From <seat>, sent <time>, receipt <n>, id <id>:`, or `From admiral, sent from a terminal at <time>, …` for the operator's terminal, or `Watch <name>, added by <seat>: probe output, not a seat's request (…)`. An `In reply to receipt <n>` or `Request <id>` line can follow it. Every line of the message text starts with `> `, so text a seat wrote never starts a header line, and control characters, line separators and bidirectional marks in it appear as escapes such as `\u{1b}`.

Each delivery carries as many whole messages as fit the client's budget, oldest first. When mail stays pending, the delivery ends with a count such as `2 messages waiting.`; a delivery that carries everything pending has no count.

To read the waiting messages, run `formation mail inbox` in that chat. It lists the 32 oldest unacknowledged envelopes and no more. With more than 32 unacknowledged, later envelopes stay unlisted until earlier ones are acknowledged. Run `formation mail ack <receipt>` after you read an envelope, so later deliveries do not repeat it.

Reading an envelope does not deliver or acknowledge it, so the next prompt still hands over any envelope no hook has delivered, including those past the first 32. To reach a later envelope that a hook has already delivered, acknowledge the envelopes you have handled, then run `formation mail inbox` again. Each reread lists the oldest 32 that remain unacknowledged.

An envelope too long for the budget is never split. When it is the oldest pending, the delivery shows its header line and then `Message text too long to show here; read it with formation mail inbox.` in place of the text, and the messages behind it follow. Read it there, then acknowledge it with `formation mail ack <receipt>`.

## Plugin package

Install the Formation CLI and skill once per machine:

```sh
npm install -g @orbit-tools/formation   # or download a release binary
formation init                           # installs skill and hooks for detected clients
```

`formation init` looks for each supported client's configuration directory:

| Client | Directory it looks for | What it writes |
| --- | --- | --- |
| Claude Code | `$CLAUDE_CONFIG_DIR`, or `~/.claude` | The skill in `skills/formation/`, and hooks merged into `settings.json` |
| Codex | `$CODEX_HOME`, or `~/.codex` | The skill in `~/.agents/skills/formation/`, and hooks merged into `hooks.json` |
| Antigravity | `~/.gemini` | The Formation plugin in `~/.gemini/config/plugins/formation/` |

Without `--provider`, `init` inspects every client whose directory exists (omitting missing directories) and prints one outcome per found client:

| Outcome | Meaning |
| --- | --- |
| Installed | The skill and hooks were written, or updated from an earlier `init` |
| Skipped: plugin-managed | A Formation plugin is already installed (for example via `make update-plugins` or `agy plugin install`); the reason prints the uninstall command. If the registry entry is not a valid plugin ID, the reason names the file to correct and prints no command |
| Skipped: refused | The directory or a target file is writable by group or other users, or a plugin registry is over 4 MiB; other clients still install, or `init` fails if none can |

`init` reads Claude Code's `plugins/installed_plugins.json` and Codex's `config.toml` whatever their mode, because it never writes them. A group-writable registry that lists a Formation plugin still skips its provider; its mode alone never refuses it. The 4 MiB cap still applies, and a symbolic link or non-regular file is not read, so its provider stays installable. For example, a `0664` `installed_plugins.json` is read the same way; the mode Claude Code creates the file with is not established here.

The Antigravity plugin directory is read only as an existence marker, and only while the receipt has no Antigravity entry. Any entry at that path counts, including a link. Once `init` manages Antigravity, the same directory is its write destination, so a group- or other-writable one is refused like any provider directory.

Pass `--provider claude` (or `codex`, or `antigravity`) to target specific clients; the plugin skip still applies. With no `--provider` and no configuration directory found, `init` fails with `no_provider`.

A rerun updates or retires unchanged files and hook groups that `init` wrote, and leaves your own edits alone. Matching files and hook groups already present before `init` remain yours: they are not adopted, duplicated, updated, or removed on a later rerun. A rerun or `formation update` refresh replaces an earlier release's Formation hook groups in place, so each event keeps one Formation hook and starts one `formation hook` process. A merged Claude or Codex hook file (`settings.json` or `hooks.json`) keeps its existing permissions when it is rewritten, and a newly created one is `0600`. A whole file that `init` owns and you have not edited — such as Antigravity's `hooks.json` — is rewritten at the mode `init` writes that file with (`0644` for Antigravity's hook file, `0755` for a script) when its contents change. An unchanged script that `init` owns is rewritten to `0755` and reported `updated` whenever its existing mode differs from `0755`, including when every execute bit is already present (such as `0555`); a matching script `init` does not own is left untouched, and other unchanged files keep their mode. `init` installs only the clients it reports as installed and never records a session or seat. After `init`:

- **Codex:** Review and trust the hooks when prompted, and again whenever they change.
- **Every client:** Open a new chat so the new hooks load; an open chat keeps the hooks it started with.
- **Permission refusal:** If `init` refuses a directory writable by others, run `chmod go-w` on that directory and rerun.
- **From a checkout:** Run `make update-plugins` instead of `init`, rerun it after pulling changes, then [check Codex mail](#check-codex-mail-after-a-refresh).

### Check Codex mail after a refresh

Codex skips a plugin hook until you trust it, and a successful install does not show that mail will arrive. After `make update-plugins` refreshes the Codex plugin, it prints what Codex's app server reports for the Formation hooks, `UserPromptSubmit` and `Stop`:

| Report | What to do |
| --- | --- |
| `NEEDS REVIEW` | Open **Settings → Hooks** (desktop app) or run `/hooks` (CLI). Review, enable and trust the named hooks |
| `trusted` | Do not approve again. Run the smoke check |
| `UNVERIFIED` | Codex gave no usable status, so trust and delivery are unverified. Check both hooks in **Settings → Hooks** or `/hooks`, then run the smoke check |

Only you approve hooks: Formation never writes Codex trust. With `codex-cli` 0.179.0, a change to any file in the installed plugin, including the skill alone, can turn a trusted hook into `modified`. The report describes the `codex` on your `PATH` and its `CODEX_HOME`, which can differ from what a desktop app uses. To print the report again, run `python3 -I scripts/report-codex-hook-trust.py` from the checkout.

Run the smoke check after each plugin refresh or Codex upgrade, and again after you approve hooks. Use a new test seat and a new token each time, such as `smoke-20261222a` in place of `<token>`:

1. Note `codex --version` (and the desktop app's version), the `formation` version in `codex plugin list`, `git rev-parse HEAD` and the trust report.
2. Restart Codex, open a new chat and send it: `Run formation mail join smoke-seat <token>, then stop. When Formation mail arrives, quote its header line. Do not run formation mail inbox or log.`
3. When that turn ends, send one message from a terminal, not from an agent chat:

   ```sh
   formation mail send smoke-seat --room <token> --id <token> --body <token>
   ```

   Note the receipt it prints.
4. Watch the test chat. If nothing arrives within a minute, send it `OK`.
5. Read the delivery record from the terminal:

   ```sh
   formation mail log <token> --seat smoke-seat --json
   ```

6. Close the test room with `formation roster close <token>`.

The check passes only when **both** are true for your receipt: the chat quotes `From admiral, sent from a terminal at …, receipt <n>, id <token>:`, and the log entry has a `delivered` time. None of these passes by itself: a `stored` message, a wake prompt, or a message read with `formation mail inbox`, which never sets `delivered`.

When the report is `NEEDS REVIEW`, run the check once **before** you approve, so you have a baseline: expect `delivered` to be `null`. Then approve the hooks, print the report again, and repeat from step 1. Keep both results: version, trust report, receipt and `delivered`.

To rehearse on a disposable profile, set `CODEX_HOME` to an empty directory, run `codex login`, `codex plugin marketplace add "$PWD"` and `codex plugin add formation@formation-local`, then use the `codex` CLI from that shell. That profile has its own trust, so a pass there says nothing about your everyday profile.

### Updating Formation

Run `formation update`, or `formation update --check` to preview changes without modifying anything.

A version change downloads the release binary and swaps the executable in place. It uses `curl` and `openssl`: before trusting any checksum, it verifies the release's signed checksum list (`formation-checksums.txt` and its `.sig`) against the Formation key built into the binary. The running binary must match its own version's signed SHA-256, and the download must match the target's, before the rename; nothing downloaded runs before it verifies. After the new binary is in place, it runs the new binary's `formation init` for the providers that an earlier `init` recorded.

An install from `@orbit-tools/formation` is updated the same way, and `update` never runs npm or any other package-registry code. It replaces only the package's `binaries/formation`, so an npm install needs `curl` and `openssl` too. The replacement also uses the advisory lock `binaries/.formation.update.lock`, which is not package content and stays after the update.

The package's `package.json`, wrapper and installer script are preserved at the installed package version, so `npm ls -g` still shows that version after `formation update`, while `formation --version` shows the new one. To move the package itself, run `npm install -g @orbit-tools/formation@<version>` yourself.

Without `--version`, it installs the newest release and never moves a newer build back. A build newer than the latest release exits `0` with `already at <current>` and prints no command. With `--version <X.Y.Z>`, it installs that exact signed release, even an older one, on an npm or release install. It never replaces a local checkout build.

A run that reports rather than replaces exits `0` and prints the command to run instead. That covers a binary that is not its version's signed release, or whose owner cannot be checked: a local checkout build, a binary changed since it was installed, a binary from a release with no signed checksum list, or an exact-version run without `curl`. The printed command verifies the signed checksum list with `openssl` before it installs the target into the binary's own directory, which for an npm install is the package's `binaries` directory. Other errors exit nonzero on stderr and print no install command:

| Code | Cause |
| --- | --- |
| `update_signature` | A release supplies a checksum list whose signature is missing or does not verify, or `openssl` is not on `PATH` |
| `update_checksum` | The signed list has a malformed entry for this platform, or the download does not match the signed SHA-256 |
| `update_resolve` | The target release has no signed checksum for this platform, or no release could be resolved |
| `update_download` | A release file could not be fetched |
| `update_lock` | Another update holds the lock beside the executable past the wait, or the lock file is a link, not a regular file, or not private to you |
| `update_conflict` | The executable changed or went missing during the update; this run left it as found |
| `update_curl` | `curl` is not on `PATH` and no `--version` names the target |
| `update_platform` | No Formation release is built for this platform |

The rename is the publication point. An error before it leaves the installed executable as it was: this run publishes nothing and tries to remove its staged download. `update_conflict` leaves the executable as found, which may be a competing update's replacement or no file. Every error skips the skill and hook refresh.

If the parent-directory sync after the rename fails, `formation update` exits nonzero, but the new executable is already at the path, and whether it survives a crash is unconfirmed. Rerun `formation update` with the same arguments to attempt the skill and hook refresh.

When the installed executable still reports the requested target, the rerun keeps it in place without downloading it again. Without `--version` the rerun resolves the newest release again, so it replaces the executable when a newer release has appeared since.

The refresh is only attempted: check the update report and the table below. An unreadable init receipt leaves convergence pending, no recorded providers means nothing is refreshed, and the new binary's `formation init` can still fail, leaving hooks as the previous `init` wrote them. The replacement takes the advisory lock `.formation.update.lock` beside the executable; the lock file stays after the update.

The installer and updater require a signed release tag matching the selected version. Manifests through v0.5.0 lack that tag. If either version fails this check, keep the existing installation. From an independently verified current checkout, run `FORMATION_INSTALL_DIR="$HOME/.local/formation-stage" sh install.sh vX.Y.Z` with a release that signs its tag. Use a fresh staging directory. Confirm `"$HOME/.local/formation-stage/formation" --version` before switching your PATH and running `formation init`.

`--check` reports `would_replace` once both signed checksums verify, or `target_unverified` if the target has no signed checksum for this platform; it leaves the installation unchanged.

In the `--json` report, `owner` is `npm` for a binary inside `@orbit-tools/formation`, `release` for another release binary, `unrecognized` for one that does not match its signed release, and `unchecked` when nothing was checked. `action` is `current`, `would_replace`, `target_unverified`, `replaced` or `report`. An npm install reports `would_replace` or `replaced` with `owner: "npm"`; earlier versions reported `would_npm_install` or `npm_installed`, which no longer occur. `command` is never an `npm install` line, and the error codes `update_npm` and `update_npm_verify` no longer occur.

A successful update does not always finish the skill and hook work. Only providers recorded by a previous `init` in the init receipt (`init.json` under `~/.formation`, or `$FORMATION_HOME`) are refreshed. Until that refresh succeeds, the installed skill and hook files stay as the previous `init` wrote them, even though the new binary is in place. The update report names the next step:

| Update report | What to do |
| --- | --- |
| No `formation init` install is recorded | Run `formation init` to install the skill and hooks |
| Skill and hook convergence is pending, because the init receipt cannot be read | Repair access to the receipt or restore a valid one, then rerun `formation update` |
| `formation init did not run with the new binary` | Run `formation init`; the new binary stays installed |

After any of these, open a new chat so the refreshed hooks load.

## Transition and compatibility

Platoon command remains opt-in behind `--cli-version 2`. Unversioned commands still use
contract version `1` (the default), and `platoon-command` has not switched defaults or been
marked shipped. Use [examples/plan.json](../examples/plan.json) as the example opening order and
[examples/duty.toml](../examples/duty.toml) as the minimal standing duty file.

| Existing surface (`--cli-version 1`, default) | Target for new groups (`--cli-version 2`) |
| --- | --- |
| Room and `--room` / `FORMATION_ROOM` | Group and `--group` / `FORMATION_GROUP` |
| `roster list`, `show`, `check`, `apply`, `close` | `group list`, `show`, `check`, `apply`, `close` (and v2 `roster` for seats) |
| `card show` and `card set` | `roster show` and `roster update` (live brief on the seat) |
| `admiral`, `chief`, `advisor` | `general`, `colonel`, `major` |
| Workspace captain and division coordination | Repository `lieutenant` and optional company `captain` |
| `solo`, `duo`, `trio`, and squad sizes | Explicit platoon `mode` (`attack` or `defend`) and actual squad membership |
| Aide, dedicated sentry, and repair toggle | No aide; watch coverage and explicit duties in both modes |

`formation procedure` was removed and archived earlier; it is not migrated. The `duty` commands
above are new group behavior rather than a replacement for a current command.

**Explicit version selection and warnings.**

- Pass `--cli-version 1` or `--cli-version 2` to disambiguate `roster list` (legacy rooms vs
  individual seats), `roster show` (room vs exact seat ID), and `completions <shell>`.
- Under `--cli-version 2`, legacy `--room`, positional `ROOM`, and `FORMATION_ROOM` remain
  accepted during the transition with deprecation warnings on stderr; stdout JSON payloads stay
  clean and match `--group` / `FORMATION_GROUP`.
- Conflicting selectors (`--group` with `--room` or `ROOM`, `FORMATION_GROUP` with
  `FORMATION_ROOM`, or `--group` on non-group commands) refuse before reading stdin or opening
  storage.
- Legacy-only actions (`roster check`, `roster apply`, `roster close`, `roster list --status`,
  `card *`) refuse under `--cli-version 2` with `unsupported_cli_version_action`. V2-only
  actions (`roster add`, `roster update`, `roster retire`, and seat list filters) refuse under
  `--cli-version 1`.
- Legacy `mail join` keeps returning `seat_dir` and creating `rooms/<room>/seats/<seat>/`.
  V2 `mail join` omits `seat_dir` and creates no `groups/<id>/`, `rooms/`, `seats/`, or
  `sessions/` folder; the first saved artifact creates only `groups/<id>/artifacts/<artifact-id>/`.

**Compatibility window.** For at least one transition release, unversioned invocations keep
contract version `1` meanings, renamed flags and environment keys stay accepted with stderr
warnings, old JSON shapes remain unchanged for legacy callers, and archived legacy rooms remain
readable (with unavailable handoff history reported explicitly rather than synthesized). Old
clients reject unfamiliar writable schemas instead of mutating a newer group store. Defaults
change only in an announced breaking release after the trial and transition checks pass.

**Migration and rollback.**

1. Keep active legacy rooms on their original writer until closed; never convert a live room in
   place.
2. Preview a closed legacy room or interim singleton store with
   `formation --cli-version 2 group import <room> --json`, then confirm with `--confirm
   --fingerprint <digest>`. Originals stay intact, committed WAL rows are preserved in the
   snapshot, only explicitly selected evidence files become artifacts, and old routes, grants,
   briefs, and mute files are never reactivated.
3. On failure, stop opening new v2 groups, finish or hand off existing groups with a compatible
   binary, and keep `formation.sqlite3`, `groups/<id>/artifacts/`, `imports/`, and legacy
   `rooms/*` backups. Resume an interrupted import with the same fingerprint or restore a tested
   backup. Never dual-write, delete legacy files automatically, or fall back to a legacy writer
   on a home database error.

## When something refuses

<!-- usage-refusals:begin -->
| Error or symptom | What to do |
| --- | --- |
| `room_required` | Several rooms are active, none are active, or one is unreadable: pass `--room <name>` (see `formation roster list`) |
| `seat_required` | The command needs a seat: run it from the seat's chat, or pass `--as <seat>` (for watch commands). The admiral gets this for seat-only watch verbs and `watch remove` without `--to` |
| `unknown_seat` from a grant command | If the seat named in the error is your explicit `--as` value, replace it with a joined seat from `formation roster show` and retry. For a bad `--to`, use a known rank or exact roster seat; for a bad `--seat`, use an exact roster seat. Check the applied roster with `formation roster show` and retry |
| `unknown_recipient` | The recipient has not joined the room. Name the exact joined seat that the refusal lists, such as `0-chief` or `0-chief-<division>`, not `chief` |
| `unknown_seat` from a mail, watch or request command | The seat has not joined the room. Run `formation mail join` first, then retry |
| `seat_dir_unavailable` | The seat folder is too open: run the `chmod -- 700` command printed in the error |
| `admiral_via_chief` | Only a seat holding the chief's rank in the applied roster mails `admiral` or adds or replaces a watch for `admiral` (`formation watch add --to admiral`). Other seats must open a request with `formation request open` |
| `opening_chief_required` | Only the room's opening chief (the chief that applied its roster, or the sole chief) or the admiral from a terminal may replace the roster, load the house catalog, revoke a grant, close the room or carry requests over. Carrying needs room authority in both rooms, each judged by its own records: the admiral, or each room's opening chief joined to that room — from one session holding each room's opening-chief seat by its local binding there (the seat names may differ), or headless with `--as <seat>` and no session naming that room's opening chief. Inside a session the recorded bindings decide and a valid nonreserved `--as` does not replace them (an invalid seat name or `--as admiral` there is refused during argument validation before room authority is checked); a refusal from the earlier room names nothing from it. Ask the chief the refusal names, run the command yourself from a terminal, or retry headless with `formation request carry --from <source-room> --room <destination-room> --as <seat>` (or `FORMATION_ROOM=<destination-room> formation request carry --from <source-room> --as <seat>`); `<seat>` must be the opening chief joined to both rooms |
| `no_roster` | No roster has been applied to the room yet: ask the chief to apply one; without one there is no chief to mail the admiral or to add a watch for the admiral. In a group that closed without one, lists are empty and only a command that needs a roster gives this refusal |
| `room_closed` | The room is closed and read-only. Open a new room or inspect it with read-only commands; `mail join`, `send` and `ack`, `card set`, `roster apply`, `grant add`, `grant withhold`, `grant revoke`, `formation house load`, `request open`, `advise`, `settle`, `pass`, `reopen`, `request carry` into it, and `formation watch add`, `pause`, `resume`, `remove`, `stop`, `run` and `wait` are refused, while `formation house check`, `formation watch list` and `formation watch check` remain available. Pending requests stay open and move on with `request carry --from`. A day grant ends when the room closes, so `grant check` and a delegated `request settle` no longer take one |
| `watches_active` | Stop the reader with `formation watch stop`, then remove every watch with `formation watch remove <name> --to <seat>` before closing |
| `not_authorized` | The seat lacks the authority class; settle it yourself or grant it with `formation grant add` |
| `room_wide_binding` from `formation request settle <request>` | A seat cannot settle a binding of `all`. The existing request remains open and unchanged; ask the admiral to settle it |
| `room_wide_binding` from `formation request open --settle` | A seat cannot settle a binding of `all`, so the one-step open stores no request. Retry `formation request open` without `--settle` to create an open request under normal holder rules (a captain's chief may hold it); the admiral can settle it. For delegated settlement, retry with `--binds <workspace>` for each concrete workspace in the intended scope |
| `duty_missing` | There is no `duty.toml` in the Formation home: run `formation init` to create the example, or write the file yourself, then run `formation duty check` |
| `invalid_duty` | Fix `duty.toml` where the error points: keep `[duty.global]`, full rank names, quoted `starting`, `during` or `closing` text and no duplicate keys. Make it a regular file, not a link, that only you can write. Then run `formation duty check` |
| `ruling_exists` | Read the standing ruling printed, then pass `--after <request>` if opening a follow-up |
| An `inbox.sqlite3` permission error in an old room | Run `chmod 600 <room>/inbox.sqlite3` |
| A new hook does nothing | Open a new chat; in Codex, trust the changed hooks |
<!-- usage-refusals:end -->

When `unknown_seat` comes from a grant command, note that a seat can be in the roster before it joins, so do not look for it in the joined seats.

## Reference

- Text a seat wrote is shown so a terminal cannot act on it. Human output writes control characters, line and paragraph separators and bidirectional marks as escapes such as `\u{1b}`; a message body keeps its line breaks and tabs, and a one-line field such as a room path or a grant limit writes them as `\n` and `\t`. JSON output writes DEL, C1 and those marks as `\u` escapes, so a decoded value is unchanged.
- `formation <command> --help` documents every subcommand, flag and output format.
- [Mail](../plugin/skills/formation/references/mail.md) and [every seat](../plugin/skills/formation/references/seat.md) document the agents' side.
- Design specs for exact behavior: [setup and update](design/setup/2_design.md), [platoon command](design/platoon-command/2_design.md), [mail log](design/mail-log/2_design.md), [watch](design/watch/2_design.md), [delegated authority](design/delegated-authority/2_design.md), [seat cards](design/_archived/seat-card/2_design.md) and [rule catalog](design/rule-catalog/2_design.md).
- A minimal version 1 roster example is in [the example roster](../examples/roster.json); `formation roster check < roster.json` validates a draft offline (`formation roster apply` requires version 2 or 3).
