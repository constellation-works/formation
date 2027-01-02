---
type: guide
summary: How an operator runs a shift in practice — what to say to the colonel, the commands worth typing yourself, and what to do when something refuses.
reader: an operator who has never run a Formation shift
question: how do I run a shift in practice?
created_date: 2026-11-24
updated_date: 2027-01-02
last_validated: 2027-01-02
---

# Using Formation

You run a shift by opening a chat with the colonel, typing the workspaces you want staffed, answering the decisions it brings you, and ending with `formation-complete`.

A **shift** is a period of coordinated work across one or more **workspaces** (projects tracked by [Orbit](https://github.com/constellation-works/orbit)). You act as the **general** (the human operator), while the **colonel** (`0-colonel`, the chat you start in) staffs a **lieutenant** (`<repo>-lt`) per repository. Shifts recorded before this release used rooms and other rank names; [older closed groups](#older-closed-groups) says how to read them.

See [Your first shift](first-shift.md) for the full walk-through before your first run. Run `formation <command> --help` for every flag, or read the [Formation skill](../plugin/skills/formation/SKILL.md) for what the agents run.

For other Formation topics, see the [documentation map](https://github.com/constellation-works/formation/blob/agent-main/docs/README.md).

**On this page**

- [Running a shift](#running-a-shift)
- [Group status](#group-status)
- [Local inbox](#local-inbox)
- [Requests and authority](#requests-and-authority)
- [Verification artifacts](#verification-artifacts)
- [Watching](#watching)
- [Hooks](#hooks)
- [Plugin package](#plugin-package)
- [Removing Formation](#removing-formation)
- [Older closed groups](#older-closed-groups)
- [When something refuses](#when-something-refuses)
- [Reference](#reference)

## Running a shift

A **seat** is one named AI session in the shift. A **platoon** is the team for one repository. In `attack` mode its sergeants work the backlog by hand. In `defend` mode Orbit's automation works it and the lieutenant handles exceptions.

| You want | What to type | Where to type it |
| --- | --- | --- |
| Open a shift | `formation orbit attack, scribe defend` | A new chat (it becomes the colonel) |
| Take a seat by hand | `formation seat orbit-lt g-23` (`formation seat <seat> <group>`) | That seat's chat |
| Check progress | `status` in chat, or `formation status` in a terminal | The colonel's chat, or your terminal |
| Add a repository | `add canon in defend mode` | The colonel's chat |
| Switch a mode | `switch scribe to attack` | The colonel's chat |
| Get more help | `add a sergeant to orbit for the dashboard` | The colonel's or lieutenant's chat |
| Grant day authority | `orbit's lieutenant can start drains today` | The colonel's chat |
| End the shift | `formation-complete` (closes the group, or one platoon in a lieutenant's chat) | The colonel's or lieutenant's chat |

Your words in chat are what count. A message between seats is a request, never your approval. If a seat lacks authority for an action, the ask goes up its chain and the colonel brings it to you.

## Group status

A terminal with no agent session is you, the general. Run `formation status` to inspect seats, your inbox, open requests, the **watch reader** (the process running timed checks) and recent mail:

```sh
formation status
watch -n 5 formation status   # keep it open in a pane
```

Status reads the selected group's current revision. It shows each platoon's reporting parent, effective and requested mode, pickup gaps and current seat assignments. A pending replacement appears alongside the incumbent's presence. Open requests appear as missed follow-ups one hour after the last holder or state change. Unavailable mail, requests or watch data stay visible as gaps. Use `--after-revision <n>` to page the group changes in JSON, taking `next_after` as the next cursor. `--full` shows visible reasons and evidence references in the text view. Status reads leave history and presence untouched.

**Which group a command uses.** Pass `--group <name>` before or after the subcommand to name it. Without that, a command uses `FORMATION_GROUP`, then the group this session has joined, then, from a terminal with no agent session, the only group that is not closed: a suspended group counts, and a closed one does not. A group from an older release is never picked this way, so name it, or give its directory path, to read it. With several groups that are not closed, or none, the command refuses with `room_required` and lists them. Run `formation group list` to see every group and `formation group show <group>` to inspect one.

Commands that act on no group, such as `init`, `update`, `uninstall`, `completions`, `hook`, `rank`, `unit kinds`, `group list`, `group add`, `group check`, `house check`, `duty check` and the offline `duty list` and `duty show`, refuse `--group`. A repeated `--group` is refused too. Both happen before a command reads stdin or opens storage.

**Definitions you can read offline.** `formation rank list` and `formation rank show <rank>` print each rank's duties, limits and commands (`general`, `colonel`, `major`, `captain`, `lieutenant`, `sergeant`, `private`; there is no `aide`). `formation unit kinds` and `formation unit show <kind>` explain the unit kinds (`army-group`, `battalion`, `company`, `platoon`, `squad`). Model line-ups stay external policy, and an offline check grants no routes.

**Migrating scripts.** Use `formation unit kinds --json` for definitions and
`formation unit list --deployed --group <group> --json` for group instances. For
one release, bare `formation unit list` still prints the same definitions and
warns on stderr, even with `--json`. Only after this warning ships in a published
release can the general separately approve a default cutover. `--group` applies only with
`--deployed`; bare `unit list` rejects it. Both JSON documents contain `units`,
but definitions have a `name` and deployed instances have an `id` and a `kind`.
An older roster-derived deployed row may have `"kind": null` because that roster
stored workspace membership without a unit kind.

**What is deployed.** `formation unit list --deployed` lists a group's units, and `formation unit show <instance>` shows one. `formation group list [--status active|suspended|closed]` lists groups from `formation.sqlite3` and closed groups from before it, and changes neither.

### Manage platoons and squads

The colonel's session or the general manages units; others are refused with `colonel_required` or `unauthorized_session`.

`formation unit add platoon <id> --provider <family> --mode <attack|defend> [--repo <repo>] [--parent <battalion|company>]` opens one repository platoon. `attack` creates its lieutenant and one sergeant. `defend` starts with the lieutenant alone and permits temporary squads. Each repository appears once per group, and a company holds up to five platoons.

`formation unit add squad <id> --parent <platoon> --reason <text> --scope <path> --exit-condition <text> [--via <superior>] [--worktree <name>] [--request-id <key>] [--private <id[:provider]>]...` reinforces a platoon with a sergeant seat. Repeating an identical active reinforcement returns the existing seat. It refuses these cases:

| Code | Cause |
| --- | --- |
| `superior_required`, `invalid_superior` | A platoon in a company is reinforced through its captain |
| `overlapping_scope` | Another squad holds the write scope or worktree |
| `mixed_platoon_provider` | The provider family differs from the platoon's |
| `squad_member_limit` | More than two privates at once. Privates are temporary helpers and hold no seat |

`formation unit retire <platoon|squad> <id> --confirm --claims <text> --evidence <ref>... --worktree <text> --helper-results <text> [--pickup-by <seat>]` retires a unit for good. It checks that cited `art-*` references are `ready`, reconciles active privates and keeps every artifact's author. It refuses abandoned work (`retirement_abandonment`), occupied obligations (`seat_obligations`) and the last required attack squad (`last_attack_squad`). Retired unit and seat IDs cannot be reused (`unit_retired`, `seat_retired`).

### Change the reporting tree

Six quiet platoons can report directly to the colonel. Group busy repositories
under a prepared captain when shared work needs coordination. Each company
takes one to five platoons. Have the captain join the intended seat first.
Verify the occupant and generation, then run the structural commands from
the bound colonel session. Use the current group revision for each change.

```sh
formation unit add company tools --platoon scribe --seat tools-capt --generation 1 --authorize-expansion --revision 1 --reason "Coordinate shared releases" --group g-23
formation unit move canon --parent tools --generation 1 --authorize-expansion --revision 2 --reason "Share release review" --group g-23
formation unit retire company tools --confirm --revision 3 --reason "Return coordination to HQ" --group g-23
```

`--authorize-expansion` explicitly extends captain reach to the incoming
repository. To return one member to the battalion, use its ID as `--parent`
and omit the captain options. Moving the final member retires the company.
Active platoon sessions, claims and worktrees stay with their owners.
Requests held by a former superior follow the new route when needed. Watches
added by moving members follow them, and remaining watches of a retiring
captain transfer at retirement. A name collision rolls back the change.

A successful change can still list pending recipients. After those seats
join, run `formation unit move --retry --revision 2 --group g-23`
with the committed revision. The retry queues missing notices once. Check
mail delivery and acknowledgement separately.

To replace a platoon's lieutenant (for example after retiring the first
seat or when its program is offline), add and join the replacement
lieutenant in the same workspace, then hand command over from the bound
colonel session:

```sh
formation unit handoff orbit --to orbit-lt-2 --revision 4 --reason "Replace retired lieutenant" --group g-23
```

Pass `--generation <n>` to fence against a stale occupant. Only the
bound colonel session may run it; the target must be an active platoon
and `--to` must be a joined lieutenant of the same workspace who does
not already command another active unit. The old lieutenant does not
need to be online or active.

The platoon's parent must be an active battalion or company with a
commander seat. A missing, inactive or wrong-kind parent, or a parent
without a commander seat, refuses with `invalid_parent`; a named commander
seat that is absent from the roster or retired refuses with
`invalid_superior`. On success, the replacement lieutenant's `reports_to`
edge is set to that parent commander as part of the handoff.

Command moves atomically with the group plan. Watches targeting the
former lieutenant transfer to the replacement. If the replacement already
has a watch of the same name, the handoff refuses with `watch_conflict`
and commits nothing: remove or rename one of the two same-named watches,
then retry.

Open requests held by the former lieutenant do not all follow the same
route. Each one follows the asker's updated reporting chain (after active
child squad commanders are reparented):

- If that chain includes the replacement lieutenant, the request transfers
  to the replacement.
- Otherwise, if the former lieutenant is not retired, is still in the
  roster, and remains in the asker's chain, that eligible former holder
  keeps the request, unread mail included.
- Otherwise the request routes to the acting colonel, the colonel running
  the handoff.

Open requests from the replacement lieutenant or seats reporting through
it can also move when they are held by the replacement's former superior.
If that holder is different from the parent commander and acting colonel,
and no longer appears in the asker's updated reporting chain, the request
transfers to the platoon's parent commander: its company captain or the
battalion colonel. For example, a cross-company handoff can record
`<request-id>:<old-capt>-><new-capt>`.

For every reassigned request, the handoff acknowledges the former holder's
unread request mail and sends the new holder a request-marked envelope.
A retained request keeps its unread mail unread. Group history records the
colonel, timestamp, reason, `unit:old->new`, and, for each reassigned
request, a `<request-id>:<old>-><new>` entry naming its actual new holder:
the replacement lieutenant, acting colonel, or parent commander. Retained
requests have no such entry. Afterwards only the new lieutenant can file
and update the platoon handover report.

Open a group from a platoon plan with `formation group add --attempt <key> [--scribe-id <id>] [--title <text>] < plan.json`; [examples/plan.json](../examples/plan.json) is the opening order with four platoons and an architecture major. Pass the group ID Scribe returned with `--scribe-id`; without it Formation allocates a unique local ID. Before anything is written, the plan must validate (one battalion, so one opening colonel) and `duty.toml` must pass one complete read; a missing or invalid file creates no group. One transaction then records the group, its opening attempt, the exact `duty.toml` text and digest, the planned seats and a pending host start for each, which names the `mail join` that completes it. Formation starts no host and creates no `groups/<id>/` directory; the artifact tree appears with the first saved artifact. Repeating the same `--attempt` returns the same group from the pinned snapshot, even after `duty.toml` changes or disappears, while a different plan, title or ID under that attempt (`group_plan_conflict`, `group_identity_conflict`) commits nothing. `formation group check < plan.json` validates the same plan offline and grants no routes.

`formation group apply <group> --revision <n> < plan.json` previews the seats a full plan adds, changes and removes; add `--confirm` to commit them as one revision. New seats inherit the duty snapshot pinned at opening. Both preview and confirmation reject changes to an existing platoon’s mode or parent with `handoff_required`. Use `unit update --mode` or `unit move` to complete the handoff. A plan must keep the battalion and opening colonel and cannot remove or reassign a seat a session has held (`membership_lifecycle`); those changes belong to the roster lifecycle. Both preview and confirmation also refuse with `membership_lifecycle`, naming the seats involved, when removing a seat would strand an active direct report — including an offline seat or a seat managed outside the plan, and an in-plan seat whose reporting line was changed with `roster update` — or when the plan newly assigns an active seat to report to a retired seat. To retry, first reassign each active report to an active parent (a valid reporting change in the plan or `roster update <seat> --reports-to <parent>`) or retire it through the roster lifecycle (`roster retire <seat> --confirm`), choosing an active parent wherever the plan pointed at a retired seat; retired reports do not block removal. `formation group update <group> --revision <n>` takes exactly one of `--title <text>`, `--clear-title`, `--suspend` or `--resume` (`--reason <text>` records why). Suspension keeps every seat binding, claim and history entry and refuses `group apply` with `group_state`, with or without `--confirm`, until the group resumes; a closed group likewise refuses `group apply` with `group_state`. Both refuse a stale `--revision` with `stale_group_revision`, and a legacy group refuses both with `legacy_read_only`. Only the colonel's session, or a caller with no agent session (the general), changes a group (`colonel_required`). A session that holds no active seat (unbound, retired or superseded by a newer join) is not the general and refuses with `unauthorized_session`, checked again inside the write so a session retired or rebound mid-command commits nothing.

### Filing group handoff reports

Use `formation group handoff <id> --json` to read a group's current reports
or its frozen archive. Use `--markdown` for a portable view and add `--unit <platoon>` to
select one platoon. Closed legacy groups report unavailable handoff history. A joined lieutenant can
file the report for the platoon they command. The joined colonel files the group summary.
The local operator terminal can read the whole document, including an archive. A joined seat
reads the reports in its command scope. The default text and Markdown quote report text with
`> ` on nonblank lines and bare `>` on blank lines, and state that a report is a record that
grants no authority.

```sh
formation group handoff g-23 --unit orbit --write --revision 0 --evidence-file checks.txt < orbit.md
formation group handoff g-23 --write --revision 0 --review orbit=1 < summary.md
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
so retries preserve both even when another group closes. Closed legacy groups can be selected
explicitly and report handoff history as unavailable.

From a joined successor seat, read that exact source with
`formation group handoff <prior-group> --unit <platoon> --markdown`. Use `--json`
for the same source, scope, and revision. The successor colonel can read the group document.
Other seats see their repository scopes. The reader verifies handoff-visible artifacts in the
originating group. An unavailable citation appears as a gap without the private path or bytes.
Reading the handoff leaves live authority, claims, requests and drains with their current owners.

### Closing a group

**A group nobody used** closes on your word alone. In your terminal, name it to see what Formation found, then confirm:

```sh
formation group close g-26
formation group close g-26 --confirm
```

It needs no suspension and no inventory. Unused means that no seat is held and nothing was recorded: no message, request, grant, rule, watch, begun seat start, named task, duty event, report, saved file, or link to another group.

The plan, its units and its planned seats do not count, but a private, a filed brief, a mode change, and a unit that was added or retired by hand do. A record that Formation cannot read or does not know counts as use.

Only you can close this way, from a terminal without an agent session, and only on a host without a fence checker (below). Formation checks again while it closes, so a seat that joins in between stops it.

Passing one of these arguments alone refuses with `plain_close_required` and prints this command, because the group needs none of them:

| Argument passed alone | Refusal |
| --- | --- |
| `--revision <n>` | `plain_close_required` |
| `--inventory <artifact>` | `plain_close_required` |
| `--inventory-file <path>` | `plain_close_required` |
| `--incomplete <reason>` | `plain_close_required` |

That refusal applies only to a group nobody used, from a terminal without an agent session, on a host without a fence checker. A used group, any other caller or a host with a valid fence checker gets `full_close_required` for the same arguments.

The complete pairs never get `plain_close_required`: `--revision <n> --inventory-file <path>` goes to evidence intake, which saves the inventory at the suspended revision and returns its artifact ID, and `--revision <n> --inventory <artifact>` without `--confirm` refuses with `close_confirmation_required` before any group lookup; with `--confirm` it takes the full close below.

Any other group needs the full close, which the rest of this section describes. `group close` then refuses with `full_close_required`, says what it found and prints the next command.

On a host whose close fence checker is incomplete or not protected, a plain close of any open group, used or not, with or without one of the single arguments above, refuses with `group_close_refused` instead of `full_close_required` or `plain_close_required`, and prints no next command: an administrator must repair or remove the checker.

Finish duty reporting and verification before suspending the group. Reconcile seats from the
leaves up, release reader and hook leases, and verify which claims, candidates and worktrees
remain under external ownership. Suspension stops new assignments and retains existing claims.
The closing general or verified colonel supplies a saved inventory artifact pinned to the
suspended revision. No command in this sequence changes an external drain or deletes evidence.

From the joined closing seat, save an owned JSON inventory file of at most 64 KiB. A file with a
missing, unknown or mistyped field is refused with the reason and its line.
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

During a shift, `formation status` names seats missing verified starting duty evidence. Starting reminders apply to current joined seats, current unjoined seats, and assignable planned seats that have a starting duty and no current verified evidence; retired seats are omitted, whether they retired after joining or while still planned. Suspending a group lists closing duty gaps for seats that have participated, including retired seats that previously participated; a gap includes verified evidence whose stored file is missing or fails its integrity check. The JSON response includes `closing_duty_gaps` when there are gaps. A close refusal reports duty gaps alongside live leases.

Use immutable `GROUP/ARTIFACT` references for required evidence. A close refuses live writers,
pending host starts, wake reservations and live leases. For a verified close, every required
starting and closing duty must have current independently verified evidence, and enabled
watches, requests, private helper results and pending mode handoffs must be reconciled.
Paused watches need no reconciliation for that close: they add no gap. Every platoon,
including a retired platoon, needs a report at its reviewed revision in the current colonel's
summary. The close transaction freezes these reports and the seat history. A waiver remains in history and does
not count as verification. Scratch can be removed after its evidence verifies in the artifact
store.

Save the file from the joined closing seat, then confirm with the returned `artifact_id`.
A closing operator may also use an existing inventory ID for the same suspended revision.

```sh
formation group close g-23 --revision 2 --inventory-file inventory.json --json
formation group close g-23 --revision 2 --inventory "$artifact_id" --confirm
```

For acknowledged gaps, the named successor records acceptance from their own joined seat in
the suspended group. Use the exact gap ID printed by verified close.

```sh
formation group handoff g-23 --accept duty/orbit-lt/closing --group-revision 2 --json
```

For each outstanding item, supply `item`, `successor`, `next_action` and the returned
`reference` as `acceptance` in the inventory. Formation binds the receipt to the
group, revision, item and issuing seat. Save the completed inventory and add
`--incomplete <reason>` to the confirmation. The archive preserves gaps and durable
references. An identical confirmation returns the same archive.

### Starting and replacing seats

`formation group start <group> [--seat <seat>]...` defaults to all non-retired planned seats. After caller and group admission, explicitly selecting a retired planned seat returns `seat_retired` before any host work. When no seat is selected, a seat that retires while the run is under way is skipped with a line in `notices`, and the rest of the batch continues. Pickup follows hierarchy order, the colonel and majors first, then any company captains, and then the platoons in plan order. Before launching a seat (`start`) or checking a hand-joined seat (`status --session`), it records a fresh start token and the occupant generation it expects; a `status` retry for a `starting` seat reuses the stored token, and `rename` sends `--session` and `--title` with no start token. Every request runs the seat provider's host adapter, `formation-host-<provider>` from `PATH`, outside any database lock. The provider comes from the group's plan. The model, effort and workspace come from the seat's current roster entry (its first assigned workspace), which `roster update` can change or clear after opening; a cleared value sends no flag and is not checked. Only a reply that names a valid session ID with that provider, and with the model and effort the roster sets, binds the seat: the binding, indexed session route, occupant generation and the verified provider, model and effort commit in one transaction, and the seat shows `online`. A wrong provider, a different or unavailable model, an invalid session ID or a session that already holds another seat leaves the seat `failed` with the action that completes it; Formation never substitutes a provider or model. To accept a different model or effort, change the seat first with `roster update <seat> --model <value>` or `--effort <value>`, or clear it with `--clear-model` or `--clear-effort`; editing only the plan can leave a roster override in place. A seat that an interrupted run left `starting` is reconciled with the adapter by its token before anything is launched again, so a retry starts only the missing session; an adapter that cannot answer, or one missing from `PATH` while a start is `starting`, leaves it `uncertain` and keeps the pending token (when the adapter is missing, `reason: host_adapter_missing` and `action` names the reconciliation command instead of a `mail join`).

One run at a time sends a seat's adapter requests. It holds the advisory lock `starts/<group>/<seat>.lock` in the Formation home until it records the last reply. In both names each capital letter becomes `~` followed by its lowercase form, so case-distinct IDs stay independent. The kernel releases the lock if the run dies. While a run holds the lock with a request pending, `roster retire`, `unit retire` and the company and mode changes that retire that seat refuse with `start_in_flight`, so no host session starts for a seat after it retires; retry once the run ends. An overlapping run sends nothing for that seat and leaves the token intact. Ordinary pickup of an already verified occupant reports `online` even during a rename, with no contention reason or action. Other overlaps, including every contended replacement, return `outcome: uncertain` and `reason: start_in_flight`. The `action` gives retry instructions and identifies the holder when available. For a handoff, recheck the occupant generation after the other run finishes and retry with `--replace --generation <n>` only if the handoff is still needed.

A seat a session joined by hand is checked with the adapter by its session ID. An unrecognized session, or a different session ID, causes `group start` to return `outcome: failed` (`reason: unverified_session`) and persist a `failed` start, never `online`; the separate staffing view (`group add` / `group apply`) still shows that bound seat as `joined`.

For a hand-joined seat that is not reconciling an interrupted `starting` check, an installed adapter that refuses the status request, does not support it, or returns an unreadable or unrecognized reply leaves the start `planned`. `group start` returns `outcome: joined` with the action `already joined (unverified by a host adapter); no join command needed`.

With no adapter on `PATH`, `group start` sends no adapter request and reports the seat from its stored start:

| Stored start | Outcome | What `group start` reports |
| --- | --- | --- |
| `planned` | `joined`, with the action `already joined (unverified by a host adapter); no join command needed` | Start `planned` |
| Verified session (`online`) | `online` | Start `online` |
| `failed` by an earlier host request against this occupant | `failed` | Start `failed` with its stored reason, such as `unverified_session`; the action names the missing adapter and the `--replace --generation <n>` handoff, which needs no adapter, then a rerun once the adapter is restored |
| `failed` from before the join | `joined`, with the `already joined` action | Start `failed` with its stored reason, such as `capacity` |

A definitive no-session reply or a different session ID fails with `reason: unverified_session`, as above. When an interrupted check has left the seat `starting`, a missing adapter or one that cannot answer instead leaves the outcome `uncertain` and keeps the pending token; with a missing adapter, the action names the reconciliation command (`reason: host_adapter_missing`) rather than `mail join`.

If a run is interrupted during the check, the next `group start` finds the seat `starting`. When the adapter reports no session for the stored token, it checks the joined session ID again and launches nothing, so only `--replace` changes the occupant.

With no adapter, a seat that is not `starting` is reported by whether a session holds it. A seat nobody holds stays a pending manual start (`outcome: manual`). A `planned` one names its `mail join` in the action, and a `failed` one keeps the action stored with the failure. An adapter that cannot start sessions also leaves an unheld seat pending, with its `mail join`.

A held seat that is not `online` is `joined` with no join command, unless a host request failed against that occupant. That seat stays `outcome: failed` with the stored `reason`. Its action names the `--replace --generation <n>` handoff, which needs no adapter, or restoring the adapter and rerunning `group start`. A failure recorded before the session joined does not count against it.

While a start is pending, `mail join` refuses another session with `start_pending`; an online seat refuses any other session with `seat_occupied`. The same `seat_occupied` refusal applies after a failed host replacement when the verified incumbent still holds the seat at the recorded generation: `mail join` refuses another session or an unbound caller, while the incumbent itself can rejoin without changing its generation. A failed initial pickup with no verified occupant leaves the seat joinable by `mail join`.

Each online seat's chat is renamed to its live brief title with exactly one `[<group>]` prefix. A host that cannot rename is reported once per occupant in `notices`, and headless sessions need no title. Only the colonel's session or the general starts seats.

Add `--replace --generation <n>` with one `--seat` to hand that seat to a new session. Only the seat's own session, the colonel or the general hands it off, against the occupant generation they read (`handoff_unauthorized`, `stale_seat_generation`). The adapter starts the successor in the seat's workspace, and the successor's binding replaces the old session at the next generation in one transaction: the seat, its roster entry and its history (both occupants) remain, while the replaced session can no longer write, deliver hooks or join the seat again.

A rejected late reply creates no binding. The JSON batch still succeeds (exit 0) and returns a failed seat entry (`outcome: failed`) with the failure detail in `action`. Read its `reason` in this order.

1. Identity checks come first. A wrong provider, model or effort, or an invalid session ID, yields `provider_mismatch`, `model_mismatch`, `effort_mismatch` or `unverified_session` respectively.
2. For a verified reply, a missing start, superseded token or changed start state yields `stale_seat_start`.
3. For a still-current token, a changed or removed launch assignment yields `assignment_changed`. Restoring the original values still advances the assignment revision.
4. A stale occupant generation at binding yields `stale_seat_start`.

Without an adapter (unless a `starting` request is still awaiting reconciliation, which stays `uncertain` with `reason: host_adapter_missing` and keeps its token) the handoff becomes a pending manual start for the replacement session's `mail join`. Pickup and replacement read identity and generation from `formation.sqlite3` only; the only file they add is each handled seat's start lock, which stays in place.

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
formation duty list --assigned --group g-23
formation duty show orbit-lt --assigned --group g-23
formation duty report orbit-lt --group g-23 --generation 1 --phase during --evidence-file checks.txt --reason "Checks passed"
formation duty verify orbit-lt --group g-23 --generation 1 --phase during --reason "Reviewed stored log"
```

The joined owner files a report or duty handoff with `--evidence-file PATH` or an existing `--artifact ID`. A different joined seat runs the verification command, which rechecks the latest report’s stored bytes. Use `block` to record a blocker or `handoff` with `--to <joined-seat>` to name a recipient. The direct commander can `waive` a phase. Each requires the seat, generation, phase and reason. Only a successful independent verification counts as verified. A later event on that phase supersedes the verdict.

### Managing seats

`formation roster` manages single seats and their live briefs: `add`, `list`, `show`, `update` and `retire`.

- **`roster list`** lists the seats of the selected group. From a terminal with no group selected it lists the seats of every group, and `--all-groups` asks for that explicitly. Filter with `--rank`, `--unit` or `--active true|false`. Active and retired seats both appear, and an offline seat is still active.
- **`roster show <seat>`** prints one seat's brief, with one `[<group>]` title prefix and live references to its grants, rules and pinned duties. It takes an exact seat ID; a rank name refuses with `ambiguous_rank_lookup`. `roster add` and `roster update` take its lines as `--brief-line '<label>: <text>'`, once per line, or all of them on stdin with `--brief-stdin`. An empty text in `roster update` removes the line. Input is limited to 64 KiB and the filed text to 8 KiB.
- **`roster update <seat>`** changes only the assignment and brief fields you pass.
- **`roster retire <seat> --confirm`** keeps the seat's history and reserves its ID (`seat_retired`). It refuses while the seat has obligations (`seat_obligations`).

The same seat ID in two groups names two separate seats.

`formation mail join <seat> --group <group>` binds this session to a seat of an existing group. It returns `group`, `seat`, `generation`, `rebound`, `replaced_session` and `scribe`. An unknown group refuses with `group_not_found`, because only `group add` opens one, and a directory path refuses with `invalid_group_id`. A session holds a seat in one group at a time.

Opening a group with `--scribe-id` links it to Scribe, which can save typed
messages from member chats. Pass the full ID from Scribe. For a local group,
give the seat name. Formation never calls Scribe for that group.

After binding a named seat, Formation checks the exact open group when eligible.
If Scribe advertises `seatless_join: true`, Formation requests membership for
the bound session without sending a seat or rank. Older versions receive the
seat and any known rank. Formation makes at most one request. A failure leaves
the Formation binding in place.

An ordinary repeat by the same session returns `unchanged` without contacting
Scribe when the host start is absent or planned. A host-started join can check
for active membership first.

Omitting the seat is deprecated. Replace bare `formation mail join` in scripts
and seat instructions with `formation mail join <seat> --group <group>`.
Legacy discovery still works for linked Scribe groups with named seats.
Success prints a warning on stderr. On failure the warning appears in the
existing diagnostic. Removal requires a published release with the warning
and separate approval.

The join line or JSON `scribe` field reports `joined`, `unchanged` (no new membership request, either because a repeat skipped Scribe or because Scribe already had the session), `not_linked` (local group), `no_session` (headless), `unavailable` (could not read Scribe) or `unconfirmed` (unexpected group or unconfirmed membership). A failed Scribe request leaves the Formation seat joined. Check the Scribe group before treating a chat as recorded.

`formation mail leave` gives up this session's own seat when that seat is not on the group's roster, for example after a join under a mistyped name. Its `--as` may name only the seat this session holds: another seat, or a call from a terminal with no session, refuses with `unauthorized_session`.

The seat and its history stay, and the session can then join another group. It refuses while the seat still has open requests, watches that mail it or a watch reader (`seat_obligations`). A seat on the roster refuses with `seat_on_roster`: the colonel hands it over or retires it.

### Switching platoon modes

The colonel or general requests a handoff with
`formation unit update scribe --mode attack --group g-23 --json`.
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

Seats talk through a mailbox per group on your machine. **Hooks** (client steps that run between turns) deliver mail into each agent chat, so agents rarely read it by hand.

You only receive mail the colonel sends you, plus request notices queued for you. Other seats reach you through a request, which appears in your inbox and in `formation request list`.

```sh
formation mail inbox
formation mail send 0-colonel --id hold-1 --body 'Hold the canon tag until I say so'
formation mail log --threads
formation mail show 42
```

`formation mail send` requires the exact seat name; `colonel` alone is not an address.

The answer and `formation mail who` say when the seat will read its mail: `listening` means now, `working` means when its turn ends, and `away` means somebody has to wake it. An idle Codex seat stays `listening` after a send has queued its wake, until its oldest undelivered mail is 2 minutes old; if no turn has started by then, it is `away`. While a watch reader runs, a sender gets one mail when its message lies unread for 10 minutes at a seat that is away, or for 60 minutes at one that is working and shows no activity.

Each message is stored with a numeric **receipt** (such as `42` above). Use `--id` with a fresh identifier per new message, and reuse the same ID if you retry a send. For text with quotes, backticks or line breaks, pass `--body-stdin` instead of `--body` and give the text on standard input, for example `< note.md`. `formation mail ack 42 43 44` acknowledges several receipts, all or none.

## Requests and authority

A **request** is a decision a seat needs: a one-sentence ask, two to four options and a recommendation. List requests waiting on you, inspect one and record your answer:

```sh
formation request list --waiting general
formation request show <request>
formation request settle <request> --option b --note 'Keep them separate'
```

You can also answer in chat. The colonel then records your answer with where you gave it, and it reads `general, relayed by 0-colonel` wherever it is shown.

**Relayed answers have a limit.** A relayed answer, grant or rule is that seat's report of your words, and Formation cannot check it against what you said. Only what you enter from a terminal reads as your own act. List everything seats recorded in your name, and overturn what is wrong:

```sh
formation request list --relayed
formation grant list --relayed
formation rule list --relayed
formation rule list --relayed --retired
formation request reopen <request>
```

`rule list --relayed` lists active rules a seat recorded for you. Add `--retired` to see retired rules a seat recorded or retired for you. The `self-entered` label marks an answer relayed by the requester or a historical grant entered by its beneficiary. New grants have `self_entered: false`.

Revoke a wrong day grant with `formation grant revoke <id>`. A standing grant returns `grant_standing`. To correct a house-file grant or rule, or restore a wrongly retired rule, run `formation house load < catalog.toml` with the corrected catalog.

Each decision belongs to an **authority class** in the built-in catalog: lieutenants ship and land (and repair where there is no sergeant), sergeants repair, and the colonel staffs. A captain or major settles only under an explicit grant. Design, breaking changes, direction, releases and operator actions stay yours. `override` belongs to nobody until granted, and `credentials` and `grant` are never delegated.

To widen authority for the day, add a **grant** (and list or revoke active grants by ID):

```sh
formation grant add --to colonel --class operator --workspace all
formation grant list
formation grant revoke 3
```

Here `--to` accepts a rank (such as `colonel` or `lieutenant`) or a specific seat name from the applied roster. A grant or withhold `--workspace` must be `all` (exact case, the default when omitted) or a workspace some seat is assigned through `workspace` or `workspaces`; any other well-formed name, including the `ALL` case slip, is refused with `unknown_workspace` and stores nothing. `--source` says where the general gave the direction: a seat must pass it, and you may leave it out in a terminal.

`grant add`, `withhold`, `revoke` and `check` print a readable result on a terminal or with `FORMATION_FORMAT=human`. Pass `--json` or set `FORMATION_FORMAT=json` for JSON; automatic output through a pipe also keeps the JSON object. The flag takes precedence over the environment.

Only you from a terminal or the joined opening colonel can add or revoke a grant or withhold, or load the house catalog. The colonel must cite your words with `--source` when adding a grant or withhold. If you give another seat authority in its chat, have it open a request of class `grant`. Only the opening colonel can relay your decision on that request and record the grant for that seat.

Grant the opening colonel authority from your terminal. A change that would let the colonel settle a class it could not settle before, or settle it under a different entry, needs you at the terminal. This includes lifting a withhold by revoking it or reloading the catalog. Closing a group and carrying requests keep their own checks.

### Multi-workspace requests

A request always binds its target. Use `--workspace` to choose it and repeat
`--binds` to add workspaces. For example, `--workspace site --binds docs`
binds both once. With only `--binds`, the first value becomes the target.
With neither flag, the target is the asker's first assigned workspace or
`all` if none. Named workspaces must appear in the applied roster.

Both `request open --settle` and a seat's later `request settle` check authority
in every bound workspace. A missing grant returns `not_authorized` and names
the workspace. Earlier requests keep their stored `binds` list. Settlement
checks and mail include their target even when the list omits it.

A request opens to the seat above its asker and moves up the chain when that seat cannot settle it: sergeant, lieutenant, the captain where there is one, colonel, then you. A major's request opens to the colonel. The [tested request routing table](design/delegated-authority/2_design.md#request-routing-table) gives every case. `request advise` adds a seat's view without changing the holder.

Every settlement, including `open --settle`, mails each joined seat among the asker and the leaders of the bound workspaces once, with the request ID on the envelope. Unjoined seats are skipped, and nobody needs to relay a settlement by hand.

- **Reading bindings:** `request show` prints a `binds` line when more than one workspace is bound or when the sole bound workspace differs from the target workspace. `--json` always includes `binds`.
- **Multi-workspace authority records:** When a delegated settlement covers several bound workspaces, `request show` prints an `authority <workspace>: grant <id>|catalog, limit …` line for each in workspace order.
- **JSON authority fields:** A delegated settlement covering several bound workspaces carries `settlement.workspaces` as `[{workspace, grant_id, limit}]`, where `null` `grant_id` means a catalog default. The settlement's own `grant_id` is the lowest ID among them, and its `limit` joins distinct limits with `; `. Single-workspace, general and older settlements omit `workspaces`.
- **Your settlements.** A terminal `request settle` prints `by general (from a terminal)` and `(grant general)`. A joined seat using `request settle --general --source <where>` prints `by general, relayed by <seat>` and `(no grant checked)`. Only the opening colonel may relay a grant decision. Both forms leave `grant_id` and `limit` null.
- **Reopening.** A terminal reopen prints `reopened  general (from a terminal)`. A joined seat using `request reopen --general` prints `reopened  general, relayed by <seat>`, adding `(self-entered)` when that seat asked. See `reopened_by`, `reopened_at`, `reopen_relayed_by` and `reopen_self_entered` in JSON and `request list --relayed` for relays.
- **Your authority records:** Neither form prints `authority` lines or carries `settlement.workspaces`, even with several bound workspaces; `request show` still prints `binds`. The chat form keeps its `--source` text and mails its notice from the relaying seat, which needs no grant. In JSON it adds `relayed_by` and `self_entered` to the settlement; `seat` stays `general` in both forms.
- **Group-wide binding (`all`).** A target or bind of `all` rules out delegated settlement (`room_wide_binding`). This includes earlier requests targeting `all` with only named binds. The general must decide. A permitted seat can relay that answer with `--general --source <where>`.

### Follow-up requests on a record

`formation request open` checks its `--record` text against standing rulings (settled requests whose settlements were not overturned by a reopen). When a ruling stands, it exits `1` with `ruling_exists` and prints the newest ruling with who settled it, the option and when.

To open a follow-up anyway, repeat `open` with `--after <request>`, naming the exact request ID the refusal printed. Any other `--after` value refuses with `ruling_exists`, and passing `--after` when no ruling stands refuses with `invalid_after`.

- **Opening and settling together:** `--settle` does not bypass this check and requires `--after` too when a ruling stands.
- **Record match:** Before matching, Formation trims leading and trailing whitespace from `--record` and compares the result with the stored record text. A different record text after trimming does not match; rulings under another record, or chat answers not yet recorded, are not matched.
- **Audit log:** A successful open records the request ID `--after` named. A refused open records only that a value was supplied.

### Filtering and carrying requests

`formation request list` puts `--blocking` requests (those holding up the asker's work) first, newest first within each group. Filter with `--waiting <seat|general>`, `--settled-by <seat>`, `--relayed` and `--since <time>`, an RFC 3339 time. `--relayed` and `--settled-by <seat>` are alternatives, so pass at most one of them.

`--relayed` selects whole requests, not individual events. A request is listed when a seat settled it with the general's answer or reopened a settlement for him, whether the relayed settlement is current or overturned, or the relayed reopen is on an overturned entry. A settlement or reopen made from a terminal cannot by itself qualify a request, so terminal-only requests are not listed.

Selection does not hide the rest of the record. For example, a relayed reopen of `a` followed by a terminal ruling of `b` lists the request with `b` as the choice and the reopened `a` named in `SETTLED BY`. A terminal reopen can still appear in the overturned history.

A text row summarizes the current settlement, or the last overturned ruling when no current settlement remains. It can include available reopen attribution and the choice each reopen overturned, but it does not give the full ruling history. Use JSON's `overturned` field or `request show` for detailed history.

`--since` goes by a request's last activity, or by its ruling when you pass `--settled-by`. With `--relayed`, it checks the ruling time of a relayed answer or the time of a relayed reopen; either can qualify when it is at or after the time.

Thus a request ruled before the time and reopened by a seat after it is listed. A name the group does not know refuses with `unknown_seat`, so an empty list means that nothing matched.

`formation request carry --from <source> --group <destination>` copies open requests from an earlier group into the new one, keeping each ID and history. Name both groups: an omitted destination refuses with `carry_endpoints_required` and the same group twice with `invalid_transfer`. The source can be a closed legacy group, which stays unchanged.

You run it from a terminal. A colonel can run it when their session is the recorded colonel of both groups. Each group judges the caller by its own records.

| Request in earlier group | What `request carry` does |
| --- | --- |
| Settled | Skips it |
| Held by you, by the colonel, or by a seat above the asker on the new roster | Keeps the holder |
| Held by any other seat; asker on the new roster | Routes to the new roster's colonel |
| Held by any other seat; asker not on it, or that colonel is missing | Routes to you and puts a notice in your inbox |

Grants are never carried. A closed group is read-only for requests: `request open`, `advise`, `settle`, `pass` and `reopen` refuse there with `group_state` and mail nothing. Closing a group settles none of its requests, so the open ones stay open in its record until you carry them. `request list` and `request show` still read a closed group.

### Who holds what in a group

- **Mail to you:** Only the colonel starts mail to `general` or brings it an unresolved request. Another seat can answer a direct question you sent it, with `formation mail send general --re <receipt>`. Every other send to `general` refuses with `general_via_colonel`.
- **Catalog defaults:** `repair` belongs to the sergeant (or the lieutenant where no sergeant is staffed), `ship` and `land` to the lieutenant, and `staffing` to the colonel. A captain or major has no defaults.
- **A captain's reach:** A captain settles only in the workspaces of platoons that report to it now. Moving a platoon out ends that authority at once (`not_authorized`).
- **Who is refused:** A `private` holds no seat, mailbox or grant (`private_no_seat`). An unbound, retired or replaced session, a session of another group and one whose `--as` names another seat refuse with `unauthorized_session`.

Every record is keyed by its group, so equal seat, request, receipt, grant or rule IDs in two groups never share authority, delivery or history.

### Grant lists and precedence

Every `grant list` form uses the flags below to ask either what is entered or who settles what. In the grouped view, a grant entered for `all` reads `all` on every seat it reaches; the seat-only view shows the workspace each seat settles it in instead. [JSON fields](#json-fields-for-grant-lists) names the workspace field each form gives.

Retired seats hold no authority. `grant check`, `grant add` and `grant withhold`
refuse a retired seat target with `seat_retired`. Rank targets skip retired
seats. Active lists omit entries for retired seats, and
`grant list --seat <seat>` returns no authority entries for a retired seat.
`grant list --history` keeps its recorded grants and withholds.

| Command | What it shows |
| --- | --- |
| `formation grant list` | Every active day grant or **withhold** (an explicit removal of authority). A day grant ends when the group closes: a closed group still lists it, but it no longer authorizes |
| `formation grant list --history` | All stored grants and withholds in ID order, including who recorded each entry and who removed it. Use this view alone, without other list filters |
| `formation grant list --relayed` | The active entries a seat recorded for you, with that seat under `ENTERED BY` |
| `formation grant list --seat <seat>` | Briefing view of what one seat settles and what is withheld |
| `formation grant list --class <class>` | Every seat that settles or is withheld `<class>`, and under which entry |
| `formation grant list --by class` | Every authority class, with the seats that settle it |
| `formation grant list --by workspace --workspace <ws>` | Winners for `<ws>`, grouped by entered workspace |
| `formation grant list --by rank --origin room` | Winners from the group's own day grants, grouped by rank |
| `formation grant list --by seat --seat <seat> --json` | One seat's winners grouped by seat, as JSON |

Each row gives the seat, its rank, the workspace the grant was entered for, where it came from (`catalog`, `grant <id>` or `withhold <id>`), its origin, the seat that relayed it and any limit. Grouped by class, classes nobody settles still show with their default holder unless `--seat`, `--rank`, `--workspace` or `--origin` narrows the view (`--class` keeps its group).

With `--workspace`, each seat shows one line per class: the winner `grant check` selects for that workspace. `--origin` filters those winners, so an overridden entry never appears as effective.

Precedence picks the winner in this order (highest priority first):

| Order | Rule |
| --- | --- |
| 1 | A seat-specific entry beats a rank entry |
| 2 | A named-workspace entry beats `all` |
| 3 | Origin layer: a day entry in the group beats house catalog, which beats catalog default |
| 4 | More recent entry beats an earlier entry |
| 5 | Tie-breaker at the same timestamp: a withhold beats a grant |

Because seat beats rank before workspace beats `all`, a seat-wide `all` grant to `site-lt` for `operator` beats a rank withhold for `lieutenant` in `site`. `grant list --workspace site --seat site-lt --class operator` therefore shows only the `all` grant with workspace `all`.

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

The `relayed_by` field names the seat that recorded an entry for you. It is `null` for a terminal entry, a catalog default or an unknown writer.

Use `formation grant list --history --json` to audit a change. Each row in `grants` includes `entered_by`, `entered_at` and `entered_via` for the original entry, plus `revoked`, `revoked_by`, `revoked_at` and `revoked_via` for its removal.

The two `via` fields distinguish `terminal` from `relay`. Missing actors on older records read `unknown`. A migration that retired an old standing grant reads `migration`. For an unrevoked row the removal fields are null and `revoked` is false. Use `grant check` to decide who can act now.

A grant's **recorded** workspace is the one it was entered for (a catalog default has no entry, so it reads the workspace it applies in). Its **effective** workspace is the one the seat settles it in. The three forms put these in different JSON fields:

| Form | Entries | Entry `workspace` | Other workspace fields |
| --- | --- | --- | --- |
| No option or `--history` | `grants` | Recorded | None |
| Seat only (`--seat <seat>`, with no other option) | `settles` and `withheld` | Effective | Top-level `workspace`: the seat's roster workspace |
| Grouped (`--by`, or `--class`, `--workspace`, `--rank` or `--origin`, with or without `--seat`) | `groups[].entries` | Recorded | `applies_in`: effective; `seat_workspace`: the seat's roster workspace |

`applies_in` appears only on grouped entries. A grant entered for `all` reads `all` in the grouped `workspace`, but the seat-only `workspace` can show the seat's own workspace instead. A script that needs the recorded workspace for one seat should use the grouped form, such as `--seat <seat> --class <class>`.

### Standing restrictions and house rules

House files use TOML or JSON. Version 1 is the legacy grants format: it holds standing withholds and may add authority classes. Version 2 first accepts declared subjects and standing rules. Version 3 has the same shape as version 2; its former `procedure_steps` and `procedures` sections are refused with `invalid_grants_file`. Your [house file](first-shift.md#the-house-file) (your prose preferences document) may point to the catalog. You approve changes to it as a diff; the colonel never adds standing entries by command. Rules describe how a seat works and grant no authority.

All versions reject positive grants and rank holders on custom classes with
`standing_grant_removed`. Remove positive entries, change custom holders to
`general` or `nobody`, and keep withholds. Use `formation grant add` only for
explicit day grants. `house check` and `house load` refuse `holder = "admiral"`
with `invalid_class`. Write `holder = "general"` for the operator or
`holder = "nobody"` for a class with no default holder. Use current rank names
for targets. An entry for `chief`, `advisor` or another former rank is refused.

A small version 2 TOML catalog looks like this:

```toml
version = 2

[[grants]]
effect = "withhold"
to = "colonel"
class = "release"
source = "example direction"

[[subjects]]
name = "reviews"
covers = "Reviewing changes"

[[rules]]
id = "review-changes"
rule = "Review changes before release."
to = ["colonel"]
workspace = ["site"]
about = ["reviews"]
source = "example direction"
```

Check a house catalog offline, or load it into a group from a terminal or as its colonel:

```sh
formation house check < catalog.toml
formation house load --group <group> < catalog.toml
formation rule list --seat 0-colonel
```

A reload retains each unchanged withhold's ID, writer and time, even if the file reorders or repeats it. Changing its scope, source or limit retires the old entry and adds a new one. The `replaced` count covers only entries removed by this load. Use `grant list --history` to see both sides of the change.

Loading into a closed group refuses with `group_state`.
`formation house check` remains available because it only checks the catalog offline.

## Verification artifacts

Groups store shift evidence metadata in `formation.sqlite3` and private file copies under `<home>/groups/<group>/artifacts/<artifact-id>/<file-name>`, created lazily on the first file-backed save. Duty reporting, group handoff and close prepare the evidence they consume. Existing IDs
remain usable through those workflows. Each workflow verifies the evidence it requires.

Back up `formation.sqlite3` and `groups/*/artifacts/` together with `HomeStore::backup_home`.
Restore into an empty private directory with `HomeStore::restore_home`. Keep the original
until the restored files have been verified. Verify restricted external references in their
authorized store.

## Watching

A **watch** is a small script that a **watch reader** runs on a timer. When the script reports something new, the reader mails it to a seat. Lieutenants set up watches for CI and the Orbit board.

`formation status` shows whether a reader is live and how many watches are on. From a terminal you can run `list` and `check`, and `stop` and `remove` with `--to <seat>`. The other watch commands need a joined seat and refuse with `seat_required`. For example:

```sh
formation watch list --group <group>
```

The watch set, the reader lease and the remembered fingerprints live in the group's records, so nothing is shared between groups.

- **A watch for you:** Only the seat holding the colonel's rank may add or replace a watch addressed to `general` (`formation watch add --to general`). Without an applied roster it refuses with `no_roster`; any other seat refuses with `general_via_colonel` and should open a request with `formation request open` instead. The check runs again at each delivery. From a terminal, you can remove such a watch with `--to general`.
- **One occupant per reader:** A reader, standby or wait belongs to the session occupying its seat. When that seat is handed to another session or retired, it ends with `unauthorized_session` and delivers nothing more. The new occupant starts its own reader.
- **Failed probes:** The `RESULT` column prints `read failed` when a probe breaks, and the seat the watch reports to gets one mail about it when the next read fails too. A single failure shows only in the list.
- **Changed by another seat:** Pausing, resuming, replacing or removing a watch mails the seat that receives it and the seat that added it, unless that seat made the change. Adding the same watch again, removing a paused one, or removing any after `formation watch stop` mails nobody.
- **Stopped reader:** If watches are on and no reader is running, the reporting seat and the seat that added the watch each get one notice. Ask a live seat to start `formation watch run` in a background shell. An idle Claude chat of such a seat reads the watches itself while its hook waits for mail, up to 55 minutes after its turn, and gets no notice at the end of a turn. `watch list` then names that seat as the reader.
- **Shift close:** Before close, capture `formation watch list --json`, run `formation watch stop`, then remove each enabled watch with `formation watch remove <name> --to <seat>` (pausing it is enough for the close itself). A verified close refuses while an enabled watch remains — the `watches` gap — or while a live reader, standby or hook-waiter lease remains. A paused watch adds no gap and does not block a verified close.
- **Partial attention reads:** When just Orbit's CI source is unavailable, a read with usable items delivers them. The incomplete CI notice waits for a second incomplete read in a row; `watch list` shows `partial` meanwhile. `watch check` includes a JSON `warning`. Unseen fingerprints stay remembered until complete reads confirm absence. The separate CI watch keeps polling independently.
- **Closed group:** Closing the group ends its reader and standbys normally, and the closed group takes no new watches. `watch list` and `watch check` remain available to a caller the group still accepts. Which refusal the other watch commands give depends on the caller. A session that held a seat before the close has no route into the group any more, so with `--group` naming it, its watch commands refuse with `unauthorized_session`, as for a handed-off occupant. A caller with no agent session that names its seat with `--as`, or the general from a terminal, passes that check and gets `group_state`.

## Hooks

Hooks deliver mail into each chat on your next message and, where supported, while an agent is idle. `formation init` installs them, and they do nothing in a chat that has not joined a group. Hooks resolve indexed host-session routes from `formation.sqlite3`, verifying the seat binding, occupant generation and open group on each step. Stale or ambiguous routes never deliver.

Each installed hook runs `formation hook --provider <client> --event <event>` and names no group. The session ID in the client's hook input is the only identity a hook uses, never a chat title, an environment variable or an earlier delivery. A group needs no directory: hooks read the seat, its mail and its watch notices from group records. A hook never binds a session or creates the Formation home. Binding is the work of a join (`mail join`) or a host pickup (`group start`). `formation init` creates the home with the example duty file when none exists, and records no session or seat. `group add` creates `formation.sqlite3`; a join or a host pickup binds into that database and never creates it.

A Codex wake is claimed only for the recipient seat's current binding in the sender's group, after a hook from that Codex session marks it idle. Codex never wakes a same-named seat in another group or any Claude Code or Antigravity session. Replacement or retirement before the claim prevents a wake to the former occupant. Eligibility is checked at claim time against the current binding, including its Codex provider and idle state.

A claim checks the seat's current generation and session route.

If handoff or retirement commits after a wake claim but before queuing, Formation makes one best-effort queue attempt to the claimed session, which belongs to the former occupant. The attempt can fail to start, time out, or return an unsuccessful result, so the wake may not reach that session.

When the queue attempt succeeds, the former occupant gets only the fixed generic wake notification, which carries no mail. Route verification on that session's next hook still prevents mail delivery for the seat. Either way, the mail stays stored; queue success or failure does not consume it, and eligibility for later hook delivery is independent of the attempt.

When a hook or send must resolve a session route and `formation.sqlite3` exists but cannot be read, it fails closed with `mail_database`. Nothing is delivered or woken. Repair or restore the database. One exception covers a Claude hook that already holds a live waiter lease when a newer build upgrades the database and it meets the newer schema: it waits for that lease to run out, at most 45 seconds after its last renewal, then wakes its session once with a line that says Formation was updated, and the hook at the end of that turn, running the installed build, delivers any mail. If that wait had already found its route or its lease gone, releasing the lease against the newer schema ends the wait silently instead, with a successful exit and no wake. If the chat closes while the hook waits for the lease to run out, it also exits silently and takes no turn. A hook that starts on the newer schema is different: its first read exits 1 with `mail_database` and wakes nobody.

These cases fail before route lookup:

| Pre-lookup condition | Result |
| --- | --- |
| Stdin is unreadable | Fails with `hook_stdin` before JSON decoding. |
| Stdin exceeds 1 MiB | Fails with `hook_input_too_large` before JSON decoding. |
| Malformed JSON, non-object payload, or missing required session field | Fails with `hook_input`. |

A Claude Code or Codex subagent hook with `agent_id` resolves no route, so it is a successful no-op even when the database is unreadable. Antigravity ignores `agent_id`, requires a string `conversationId`, and routes through that conversation like any other host session.

| Client | When mail is delivered | Idle behavior |
| --- | --- | --- |
| Claude Code | On prompt submit (`UserPromptSubmit`) and idle `Stop` | Holds up to 55 minutes and wakes when mail arrives; later mail waits for your next message. While it holds it also reads the group's watches if [no reader is running](#watching) |
| Codex | On prompt submit (`UserPromptSubmit`) and `Stop` | Queues a wake for an idle chat (qualified only on the tested desktop build) |
| Antigravity | On prompt submit (`PreInvocation`) and `Stop` | No idle wake; mail waits for the next turn or stop |

If `formation` is absent from `PATH`, both installed hooks for Claude Code and Codex exit successfully without writing to stdout. This is an intentional no-op: [Claude Code treats blank output with exit 0 as success](https://code.claude.com/docs/en/hooks#exit-code-0), and [Codex treats exit 0 with no output as success and continues](https://developers.openai.com/codex/hooks). Codex's `Stop` event expects JSON when a hook returns output, but no output is a valid success; `{}` is not required.

Desktop apps launched from Finder or Dock on macOS do not load shell startup files. `formation init` checks trusted absolute `PATH` entries and warns when `formation` is missing or lives in a shell-only directory (`~/.local/bin`, `~/.cargo/bin`, Homebrew, `nvm`, `fnm`, `volta`). Launch the client from a shell with that `PATH`, or expose `formation` on the desktop `PATH`, then open a new chat.

Each delivery opens with one line saying that a message is a request, never approval. Each message then starts with a header line that Formation writes: `From <seat>, sent <time>, receipt <n>, id <id>:`, or `From general, sent from a terminal at <time>, …` for your terminal, or `Watch <name>, added by <seat>: probe output, not a seat's request (…)`. An `In reply to receipt <n>` or `Request <id>` line can follow it. Every nonempty line of the message text starts with `> `, and an empty line is a bare `>`, so text a seat wrote never starts a header line, and control characters, line separators and bidirectional marks in it appear as escapes such as `\u{1b}`.

Each delivery carries as many whole messages as fit the client's budget, oldest first. When mail stays pending, the delivery ends with a count such as `2 messages waiting.`; a delivery that carries everything pending has no count.

To read the waiting messages, run `formation mail inbox` in that chat. It lists the 32 oldest unacknowledged envelopes and no more. With more than 32 unacknowledged, later envelopes stay unlisted until earlier ones are acknowledged. Run `formation mail ack <receipt>` after handling an envelope to remove it from the unacknowledged inbox; acknowledging earlier envelopes lets later ones appear in a subsequent listing.

Acknowledge a still-undelivered envelope to keep it out of a hook. Hooks skip envelopes they have already delivered, whether or not those envelopes have been acknowledged.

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
| Installed | The skill and hooks were written or updated from an earlier `init`. If a hook file was preserved instead of merged or overwritten, `init` leaves it untouched and names the file and recovery command in its next steps |
| Skipped: plugin-managed | `init` detected at least one qualifying plugin entry for this provider (or Antigravity's plugin-directory marker). This reports registry/configuration state; it does not verify that the client has loaded the plugin's hooks or skill. See the [detection rules](https://github.com/constellation-works/formation/blob/agent-main/docs/design/setup/2_design.md#4-coexisting-with-the-plugins) |
| Skipped: refused | A provider directory or install target is group/other-writable, `~/.agents` is a symbolic link for Codex, or a file read for plugin detection exceeds 4 MiB; other clients still install, or `init` fails if none can |

A valid Codex or Claude plugin ID gets an uninstall command; an invalid ID names the registry file and prints no command. Antigravity names `agy plugin uninstall formation`.

The registry checks evaluate entries independently: `init` skips a provider when at least one entry qualifies, and an entry that does not qualify does not cancel a qualifying sibling.

Codex qualifies when `$CODEX_HOME/config.toml` (default `~/.codex/config.toml`) has at least one `[plugins."formation@…"]` table whose `enabled` key is omitted or boolean `true`. Each table is checked separately; `enabled = false` and non-boolean values such as strings or numbers do not qualify. A disabled or invalid table does not prevent another qualifying table from making Codex plugin-managed.

Claude Code qualifies when `plugins/installed_plugins.json` has at least one `formation@…` entry with an array containing a `"scope": "user"` record, and that ID is not explicitly `false` in `settings.json`'s `enabledPlugins`. An explicit `false` disables only that ID; another user-scope ID that is not explicitly disabled still makes Claude plugin-managed. Empty arrays, non-array or malformed entries, and `project`/`local`-only records do not qualify. In `enabledPlugins`, only boolean `false` disables an ID; absent or non-boolean values do not.

These checks do not inspect the plugin payload or ask the client whether it loaded the plugin's hooks and skill. A plugin-managed skip therefore reports the detected registry/configuration state, not successful hook or skill loading.

After it finds a user-scope Claude candidate, `init` reads `settings.json` to check whether that plugin is explicitly disabled. These plugin-detection reads ignore group- or other-write mode bits, so a `0664` registry or settings file can still identify an active plugin.

When Claude is installable and `init` merges hooks into `settings.json`, the normal install-target check still refuses a group- or other-writable settings file. The read-only detection check does not relax that merge policy.

The 4 MiB cap applies to each regular file read for plugin detection. An oversized file is refused for its provider; other providers can still install, or `init` fails if none can.

A link or non-regular `installed_plugins.json` or Codex `config.toml` is not read, so that provider remains installable. A linked or malformed Claude `settings.json` supplies no disabled IDs. The mode Claude Code creates these files with is not established here.

The Antigravity plugin directory is read only as an existence marker, and only while the receipt has no Antigravity entry. Any entry at that path counts, including a link. Once `init` manages Antigravity, the same directory is its write destination, so a group- or other-writable one is refused like any provider directory.

Pass `--provider claude` (or `codex`, or `antigravity`) to target specific clients; the plugin skip still applies. With no `--provider` and no configuration directory found, `init` fails with `no_provider`.

A rerun updates or retires unchanged files and hook groups that `init` wrote, and leaves your own edits alone. Matching files and hook groups already present before `init` remain yours: they are not adopted, duplicated, updated, or removed on a later rerun. A rerun or `formation update` refresh replaces an earlier release's Formation hook groups in place, so each event keeps one Formation hook and starts one `formation hook` process. A merged Claude or Codex hook file (`settings.json` or `hooks.json`) keeps its existing permissions when it is rewritten, and a newly created one is `0600`. A whole file that `init` owns and you have not edited — such as Antigravity's `hooks.json` — is rewritten at the mode `init` writes that file with (`0644` for Antigravity's hook file, `0755` for a script) when its contents change. An unchanged script that `init` owns is rewritten to `0755` and reported `updated` whenever its existing mode differs from `0755`, including when every execute bit is already present (such as `0555`); a matching script `init` does not own is left untouched, and other unchanged files keep their mode. `init` installs only the clients it reports as installed and never records a session or seat. After `init`:

- **Codex:** Review and trust the hooks when prompted, and again whenever they change.
- **Every client:** Open a new chat so the new hooks load; an open chat keeps the hooks it started with.
- **Desktop `PATH` check:** `init` runs a non-executing filtered scan of trusted absolute `PATH` entries and reports `hook_executable` (`candidate`, `shell_only`, `untrusted_path`, or `missing`, always with `verified: false`). A filtered candidate is not a verified launcher command; if `init` warns, clean untrusted `PATH` entries or expose `formation` on your desktop `PATH`.
- **Permission refusal:** If `init` refuses a directory writable by others, run `chmod go-w` on that directory and rerun.
- **Symlinked `~/.agents` (Codex):** `init` and `uninstall` refuse Codex when `~/.agents` is a symbolic link (earlier 0.7.0 accepted that on `init`). Replace `~/.agents` with a real directory and rerun `formation init`.
- **From a checkout:** Run `make update-plugins` instead of `init`, rerun it after pulling changes, then [check Codex mail](#check-codex-mail-after-a-refresh).

### Check Codex mail after a refresh

In Codex, `formation status` and `formation mail who` check the local CLI profile and current directory. From a terminal, the check runs when the group shows a Codex seat. `status` runs it only after a successful read of a versioned group; when you inspect an archived room, it does not run the hook check. Check other hosts separately.

If hooks changed, are disabled or cannot be verified, a warning on stderr points to **Settings → Hooks** or `/hooks`. Review each hook before you enable or trust it. JSON output and delivery routes stay unchanged.

Codex skips a plugin hook until you trust it, and a successful install does not show that mail will arrive. After `make update-plugins` refreshes the Codex plugin, Formation uses the `codex` CLI on your `PATH` to start `codex app-server` and request its `hooks/list` for the script's checkout root, not for your current directory, even when launched from a subdirectory. The report describes the CLI's `CODEX_HOME`, which can differ from what a desktop app uses:

It identifies the installed plugin `formation@formation-local` across all listing entries. Only its `UserPromptSubmit` and `Stop` mail hooks — the two events in the plugin bundle — get per-event verdicts, which decide `trusted`, `NEEDS REVIEW`, or `UNVERIFIED`. Printed source paths cover every entry for that plugin, whatever the event, so an extra same-plugin source such as `SessionStart` appears but does not by itself change the mail verdicts:

| Report | What to do |
| --- | --- |
| `NEEDS REVIEW` | Open **Settings → Hooks** (desktop app) or run `/hooks` (CLI). Review, enable and trust the named hooks |
| `trusted` | Do not approve again. Run the smoke check |
| `UNVERIFIED` | Codex gave no usable status, so trust and delivery are unverified. Check both hooks in **Settings → Hooks** or `/hooks`, then run the smoke check |

Only you approve hooks: Formation never writes Codex trust. With `codex-cli` 0.179.0, a change to any file in the installed plugin, including the skill alone, can turn a trusted hook into `modified`. To print the report again, run `python3 -I scripts/report-codex-hook-trust.py` from the checkout.

Run the smoke check after each plugin refresh or Codex upgrade, and again after you approve hooks. It opens a small test group with one seat, so run it between shifts: a second group that is not closed makes other terminal commands ask for `--group`. Use a new token each time, such as `smoke-20261222a`, in place of `<token>`:

1. Note `codex --version` (and the desktop app's version), the `formation` version in `codex plugin list`, `git rev-parse HEAD` and the trust report.
2. Open the test group from your terminal:

   ```sh
   echo '{"version":1,"units":[{"id":"hq","kind":"battalion"}]}' | formation group add --attempt <token> --scribe-id <token>
   ```

3. Restart Codex, open a new chat and send it: `Run formation mail join 0-colonel --group <token>, then stop. When Formation mail arrives, quote its header line. Do not run formation mail inbox or log.`
4. When that turn ends, send one message from your terminal, not from an agent chat:

   ```sh
   formation mail send 0-colonel --group <token> --id <token> --body <token>
   ```

   Note the receipt it prints.
5. Watch the test chat. If nothing arrives within a minute, send it `OK`.
6. Read the delivery record from your terminal:

   ```sh
   formation mail log --group <token> --seat 0-colonel --json
   ```

7. Close the test group. Suspend it from your terminal:

   ```sh
   formation group update <token> --revision 1 --suspend
   ```

   Send the test chat: `Prepare the incomplete close of group <token> at revision 2. For each of handoff-summary, duty/0-colonel/starting and duty/0-colonel/closing, run formation group handoff <token> --accept <item> --group-revision 2 --json. List the three in the inventory's outstanding, each with successor 0-colonel, next_action "none" and the returned reference as acceptance. No outside writer works for this group. Save the inventory with formation group close <token> --revision 2 --inventory-file and tell me the artifact ID.` The inventory's shape is in [closing a group](#closing-a-group). Then confirm from your terminal with that ID:

   ```sh
   formation group close <token> --revision 2 --inventory <artifact-id> --confirm --incomplete "mail check only"
   ```

The check passes only when **both** are true for your receipt: the chat quotes `From general, sent from a terminal at …, receipt <n>, id <token>:`, and the log entry has a `delivered` time. None of these passes by itself: a `stored` message, a wake prompt, or a message read with `formation mail inbox`, which never sets `delivered`.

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

In the `--json` report, `binary` is the executable path as a string; a path that is not valid UTF-8 is rendered lossily, with invalid bytes replaced, while a recovery `command` still names the exact directory. `owner` is `npm` for a binary inside `@orbit-tools/formation`, `release` for another release binary, `unrecognized` for one that does not match its signed release, and `unchecked` when nothing was checked. `action` is `current`, `would_replace`, `target_unverified`, `replaced` or `report`. An npm install reports `would_replace` or `replaced` with `owner: "npm"`; earlier versions reported `would_npm_install` or `npm_installed`, which no longer occur. `command` is never an `npm install` line, and the error codes `update_npm` and `update_npm_verify` no longer occur.

A successful update does not always finish the skill and hook work. Only providers recorded by a previous `init` in the init receipt (`init.json` under `~/.formation`, or `$FORMATION_HOME`) are refreshed. Until that refresh succeeds, the installed skill and hook files stay as the previous `init` wrote them, even though the new binary is in place. The update report names the next step:

| Update report | What to do |
| --- | --- |
| No `formation init` install is recorded | Run `formation init` to install the skill and hooks |
| Skill and hook convergence is pending, because the init receipt cannot be read | Repair access to the receipt or restore a valid one, then rerun `formation update` |
| `formation init did not run with the new binary` | Run `formation init`; the new binary stays installed |

After any of these, open a new chat so the refreshed hooks load.

## Removing Formation

Finish your shift and quit the clients. Run cleanup **before removing the CLI**. Use the same home and client profiles as for `formation init`, including any overrides for `FORMATION_HOME`, `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. If your version lacks `uninstall`, install a release that includes it first.

### Installed with npm

```sh
formation uninstall            # preview only
formation uninstall --confirm  # apply after reviewing the paths
npm uninstall -g @orbit-tools/formation
```

### Installed with the standalone installer

Use the install directory you chose. The default is `~/.local/bin`.

```sh
binary="${FORMATION_INSTALL_DIR:-$HOME/.local/bin}/formation"
"$binary" uninstall
"$binary" uninstall --confirm
rm -- "$binary"
```

### What stays

Review any preserved paths before removing the executable. Restart the clients to reload their settings. You can repeat cleanup safely. Add `--json` to either cleanup command for a machine-readable report.

- **Skills and hooks.** Cleanup removes only unchanged files and hook groups that `init` recorded. It keeps edited files and groups, links, pre-existing hooks, unrelated settings and separate plugin installations. Claude Code's `settings.json` and Codex's `hooks.json` can retain an empty `hooks` object. Check any edited hooks yourself if you want to stop them calling Formation.
- **Shift data.** Your Formation home (`~/.formation` or `$FORMATION_HOME`) keeps `duty.toml`, `formation.sqlite3` with groups, seats and mail, any older rooms, `init.lock` and the updated `init.json` receipt.
- **Ownership.** With no receipt, cleanup leaves client files alone. If the receipt is invalid, restore a valid backup before retrying. If other profiles remain on the receipt, repeat cleanup with each profile before removing the CLI. The Codex skill is shared across Codex profiles under the same home.

## Older closed groups

Groups from before `formation.sqlite3` were called rooms and used other ranks. Every one is closed, and you can still read them. `group list` marks them, and `group show`, `status`, `roster list`, `roster show <seat>`, `mail log`, `sent`, `inbox` and `who`, and the `request`, `grant`, `rule` and `watch` lists read one with `--group <name>`. They keep their original seat and rank names: `admiral` is the general, `chief` the colonel, `advisor` a major and a workspace `captain` a lieutenant.

`roster show` marks each line a seat filed itself with `[filed]`. A seat that joined without being on a roster is listed as `unlisted`. Handoff history from before group handoffs is reported as unavailable.

No command changes a room's rows or its database file: every write refuses with `legacy_read_only`. A read can create or rewrite one file, the room's `-shm` WAL index, and only when the room has a `-wal` file but no usable `-shm`: SQLite then builds the index so the read sees the rows the log holds. A room with no `-wal` file is read from its database file alone, and nothing is created. If a group cannot be read, `group list` names it on stderr and lists the others. The rooms are in `rooms` in the Formation home. If that folder is a link, belongs to another account or is open to other accounts, every command that looks a room up by name refuses with `mail_file`, and nothing is deleted. Put a plain folder with mode 700 back and the groups read again. `group add --from` and `request carry --from` accept one as their source and leave it as it was.

Group names stay unique across both kinds. The [changelog](../CHANGELOG.md) lists every command, flag and value that was removed with the old rooms, and what to use now.

## When something refuses

<!-- usage-refusals:begin -->
| Error or symptom | What to do |
| --- | --- |
| `room_required` | With no `--group` or `FORMATION_GROUP`, the command refuses when this session has joined no group, when there is no session and no operator terminal, or when an operator terminal finds zero or several groups that are not closed, suspended ones included: pass `--group <name>` (see `formation group list`) |
| `seat_required` | The command needs a seat: run it from the seat's chat, or pass `--as <seat>` (for watch commands). From your terminal you get this for seat-only watch verbs and `watch remove` without `--to` |
| `unknown_seat` from a grant command | If the seat named in the error is your explicit `--as` value, replace it with a joined seat from `formation roster list` and retry. For a bad `--to`, use a known rank or exact roster seat; for a bad `--seat`, use an exact roster seat. Check the applied roster with `formation roster list` and retry |
| `unknown_recipient` | The recipient has not joined the group. Name the exact joined seat that the refusal lists, such as `0-colonel`, not `colonel` |
| `unknown_seat` from `formation request list --waiting` or `--settled-by` | The name is not a seat and no request names it. Correct the filter to a seat from `formation roster list`, or to `general` (`admiral` in a legacy group), then retry. A filter never joins a seat |
| `unknown_seat` saying the seat is not in the applied roster, from `formation request list --as <seat>`, `formation request show <id> --as <seat>`, or a request write from a joined seat | The `--as` seat may have joined, but it is not in the applied roster, so `mail join` cannot add it. Use an exact seat from `formation roster list`, then retry |
| `unknown_seat` naming your own seat (`--as`) from a mail, watch command or request write, saying the seat is not an active seat in the group or has not joined the group | Your seat has not joined the group. From that seat's session, run `formation mail join <seat> --group <group>`, then retry |
| A refusal saying your `--as` seat is retired (`unknown_seat`, or `seat_required` from a grant command) | A retired seat can never join again. Retry as a joined seat eligible for this command: `roster list --group <group> --active true` also lists unjoined `planned` seats, so use `online`/`offline`, not `planned`; a `planned` eligible seat must join first |
| `general_via_colonel` | Only the colonel starts mail to `general` or adds or replaces a watch for it (`formation watch add --to general`). Other seats must open a request with `formation request open`; to answer a direct question from the general, use `formation mail send general --re <receipt>` |
| `opening_colonel_required` | Use your terminal or ask the joined opening colonel to change grants, load the catalog, settle a grant request or carry requests. Carry requires authority in both groups. From a terminal, settle without `--general` or `--source` |
| `own_authority` | The opening colonel cannot gain authority or change its authorizing entry. Check the named class and workspace with `formation grant check`. If you intend the change, make it yourself from a terminal |
| `colonel_required` | Only the colonel's session or you from a terminal may change the group, its units or its seats |
| `unauthorized_session` (`session is bound to seat` / `session is bound to group`) | This session holds an active seat, so do not join again: retry using the bound seat or group named in the refusal, dropping mismatched `--as` or `--group`; joining the other group risks `cross_group_conflict` |
| `unauthorized_session` with no usable binding (`session is not bound to an active seat`) | No usable binding; passing `--as` cannot bind it. Join a joinable seat from its chat (`formation mail join <seat> --group <group>`). A retired seat cannot join again: retry from an eligible joined `online`/`offline` seat's session or an operator terminal |
| `cross_group_conflict` | This session already holds a seat in another group. If that seat is not on its group's roster, give it up with `formation mail leave`, then join again. If it is, the colonel of that group hands it over or retires it |
| `no_roster` | The group has no roster, so it has no colonel to mail `general` or to add a watch for it. In a legacy group that closed without one, lists are empty and only a command that needs a roster gives this refusal |
| `group_state` | The group is suspended or closed. A closed group is read-only: read it with `group show`, `mail log`, `request list`, `watch list` and the other lists, and open a new group for new work. Its open requests stay open and move on with `request carry --from`. Its day grants no longer authorize anything |
| `legacy_read_only` | The group is from before `formation.sqlite3` and can only be read. Use another group |
| `room_setting_removed` | `FORMATION_ROOM` is set and no longer read: unset it, and set `FORMATION_GROUP` or pass `--group` |
| `not_authorized` | Check the named workspace. A seat needs authority for the target and every additional binding. Settle it yourself or grant the missing authority with `formation grant add` |
| `room_wide_binding` from `formation request settle <request>` | The request remains open and unchanged. Even an earlier target of `all` with named binds needs the general. Either settle it yourself from a terminal or have a permitted seat relay your answer |
| `room_wide_binding` from `formation request open --settle` | A target or bind of `all` means the one-step open stores no request. Retry `formation request open` without `--settle` for the general to decide, or name only concrete workspaces for delegated settlement |
| `duty_missing` | There is no `duty.toml` in the Formation home: run `formation init` to create the example, or write the file yourself, then run `formation duty check` |
| `invalid_duty` | Fix `duty.toml` where the error points: keep `[duty.global]`, full rank names, quoted `starting`, `during` or `closing` text and no duplicate keys. Make it a regular file, not a link, that only you can write. Then run `formation duty check` |
| `ruling_exists` | Read the standing ruling printed, then pass `--after <request>` if opening a follow-up |
| An `inbox.sqlite3` permission error in a legacy group | Run `chmod 600 <group>/inbox.sqlite3` |
| A new hook does nothing | Open a new chat; in Codex, trust the changed hooks |
<!-- usage-refusals:end -->

When `unknown_seat` comes from a grant command, note that a seat can be in the roster before it joins, so do not look for it in the joined seats.

## Reference

- Text a seat wrote is shown so a terminal cannot act on it. Human output writes control characters, line and paragraph separators and bidirectional marks as escapes such as `\u{1b}`; a message body keeps its line breaks and tabs, and a one-line field such as a room path or a grant limit writes them as `\n` and `\t`. JSON output writes DEL, C1 and those marks as `\u` escapes, so a decoded value is unchanged.
- `formation <command> --help` documents every subcommand, flag and output format.
- [Mail](../plugin/skills/formation/references/mail.md) and [every seat](../plugin/skills/formation/references/seat.md) document the agents' side.
- Design specs for exact behavior: [setup and update](design/setup/2_design.md), [platoon command](design/0-formation/references/released-cli.md), [mail log](design/mail-log/2_design.md), [watch](design/watch/2_design.md), [delegated authority](design/delegated-authority/2_design.md) and [rule catalog](design/rule-catalog/2_design.md).
- [examples/plan.json](../examples/plan.json) is an example opening plan, and [examples/duty.toml](../examples/duty.toml) the minimal standing duty file. `formation group check < plan.json` validates a draft offline.
