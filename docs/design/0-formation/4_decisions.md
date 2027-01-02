---
title: Formation — Project decisions
owner: codex
created_date: 2026-12-19
updated_date: 2027-01-02
status: Draft
feature: 0-formation
doc_role: decisions
type: design
summary: Standing choices for delegation, accountability and temporary help in a group.
tags: [0-formation]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [standing-groups, delegated-authority, watch, shift-messaging]
related_artifacts: []
---

# Formation — Project decisions

> Standing groups are unbuilt. [Current behavior](2_design.md#today) · [Accepted choices](../standing-groups/4_decisions.md)

The first entry describes the target model. The earlier decisions below it
preserve the reasoning behind the released CLI. In the target design, the
lead takes the colonel's coordinating role, a seat carries the assignment and
the [new files](../standing-groups/2_design.md#1-two-files-one-format)
replace the machine duty file and house catalog.

## Contents

- [Separate the group from the shift](#separate-the-group-from-the-shift)
- [Company formation follows workload](#company-formation-follows-workload)
- [One operator contact throughout the shift](#one-operator-contact-throughout-the-shift)
- [A private works through the sergeant](#a-private-works-through-the-sergeant)
- [One database, editable duties and durable files](#one-database-editable-duties-and-durable-files)
- [Host pickup goes through a per-provider adapter](#host-pickup-goes-through-a-per-provider-adapter)
- [Closing without a fence checker rests on the closer's statement](#closing-without-a-fence-checker-rests-on-the-closers-statement)
- [An unused group closes on the general's word](#an-unused-group-closes-on-the-generals-word)
- [Legacy commands are removed at once, deviating from STD-01@7 §R35](#legacy-commands-are-removed-at-once-deviating-from-std-017-r35)
- [Warn before changing the default for unit list](#warn-before-changing-the-default-for-unit-list)
- [Task References](#task-references)

## Separate the group from the shift

**Recorded:** 2026-12-30

**Principles:** CP-1 and CP-3. Make the lifetime of every right and record explicit.

### Context

Reopening a working roster for a new day could carry old authority into
new work. Starting from scratch each time loses continuity when the set
of workspaces changes.

### Decision

Give each team a stable registered group. Open a fresh shift with a copy
of its definition and preserve the records of the previous shift. Route
unanswered operator questions forward once. Apply this distinction to
future records by asking whether they describe the team or one period
of work.

### Consequences

- Cost: operators must maintain a definition separately from the active
  roster and decide when changes should apply to work in progress.
- See the [three accepted choices](../standing-groups/4_decisions.md)
  on operator presence, explicit grants and unit definitions.

## Company formation follows workload

**Recorded:** 2026-12-19

**Principles:** CP-5 over CP-4. The colonel must account for the actual cost of coordination.

### Context

A rule that creates companies at six platoons treats six quiet drains like six
simultaneous incidents. The former may need no intervention while the latter
may already have overwhelmed the colonel at three.

### Decision

Review the reporting load when a sixth platoon arrives or when handling requests
starts to slip. Give a captain a coherent set of repositories and specific
coordination work. Keep a hard limit of five platoons per company. Apply the
same test when deciding whether to dissolve a company.

### Consequences

- The colonel can explain what the captain will take over and measure the effect.
- Cost: Two groups with the same roster size can have different reporting trees.
  The roster must expose actual parents and the reason for each change.

## One operator contact throughout the shift

**Recorded:** 2026-12-19

**Principles:** CP-3 and CP-9. Every unresolved decision has one route to the operator.

### Context

Adding peer chiefs would spread the work while leaving the general to reconcile
their requests. An aide would add another handoff for routine messages.

### Decision

Keep a single colonel. Delegate operations to captains and request advice from
majors. Add neither an aide nor a second operator contact when the group grows.
A replacement takes over the colonel's seat through a recorded handoff.

### Consequences

- A consultation leaves the original decision holder responsible.
- Cost: If the colonel cannot be reached, new operator decisions wait for
  recovery or an authenticated replacement. Work within existing grants can continue.

## A private works through the sergeant

**Recorded:** 2026-12-19

**Principles:** CP-1 over CP-4. Keep an accountable owner for work even when a helper is disposable.

### Context

Giving each temporary helper a seat would create independent routes, grants and
closing duties for short pieces of a single assignment.

### Decision

Count every active private toward squad capacity. The sergeant scopes the
work, checks the result and records evidence. Work requiring a durable owner
or independent authority goes to an actual seat.

### Consequences

- A helper cannot inherit a grant or serve as an independent approving seat.
- Cost: The sergeant must reconcile unfinished work and preserve evidence
  before releasing a helper or handing off the squad.

## One database, editable duties and durable files

**Recorded:** 2026-12-20

**Principles:** CP-1 and CP-3. Preserve evidence and keep one authoritative
source for each kind of state.

### Context

A room database and separate session pointer can disagree after a crash.
Finding prior shifts requires directory scans. Cleanup can destroy the only
copy of evidence when a review links to build output. Editing a standing
instruction should be as simple as editing a file.

### Decision

Use one local `formation.sqlite3` per home and index session bindings there.
Use `duty.toml` for standing text with `starting`, `during` and `closing`
at every scope. Freeze the text a group used for historical verification.
Keep durable files under `groups/<id>/artifacts/`. Store seat identity and
occupant generation with each artifact. A roster entry needs no filesystem
location. Workspace scratch remains disposable.
See [storage and duty contracts](references/released-cli.md#one-store-per-formation-home).

### Consequences

- The group and seat transition can commit with its session route. Every
  repository must enforce group isolation. A busy writer now affects all
  groups, so test concurrent groups before switching defaults.
- An operator can edit duties without a database migration. Corrections
  become effective in the next group. Existing evidence retains its meaning.
- V2 drops the seat folder and `seat_dir` join field. Legacy clients retain
  both. Import preserves the original files and promotes only selected
  evidence, so old scratch cannot silently become current state.
- Backups must include the artifact tree. Keeping evidence across shifts
  consumes disk, and deletion requires a separate retention decision.

## Host pickup goes through a per-provider adapter

**Recorded:** 2026-12-20

**Principles:** CP-1 and CP-3. Bind only what a host verified, and keep each
pending start visible until the receiving side confirms it.

### Context

Hosts differ in how they start and rename chats, and a start can be
interrupted after the host launched a session but before Formation recorded
it. Retrying blindly would start a duplicate session. Trusting a joined
session or a reported model would let a wrong provider, a substituted model or
an unverified session claim a seat.

### Decision

`formation group start` runs one adapter per provider family,
`formation-host-<provider>` on `PATH`, for `start`, `status` and `rename`.
Persist a fresh start token and the expected occupant generation before each
`start` request (and before a `status` check of a hand-joined seat), reuse the
persisted token when retrying `status` on a `starting` seat, send `--session`
and `--title` with no start token for `rename`, and run every adapter call
outside any database lock. Bind a seat only from a reply whose session ID is
valid and free, whose provider matches the plan and whose model and effort
match the seat's current roster entry when it sets them, together with the
session route, generation and verified identity in one transaction.
After identity verification, check the start state and token, then recheck
the launch assignment and its revision before binding at the expected
occupant generation. A changed, restored or removed assignment on a current
request fails with `assignment_changed` and creates no binding.
Reconcile a `starting` seat by its token, and a hand-joined seat by its
session ID, before launching; an unrecognized hand-joined session reports
`outcome: failed` (`reason: unverified_session`) and persists a `failed` start
while the separate staffing view stays `joined`. An interrupted hand-joined
check leaves the seat `starting` without replacement intent: when the host
reports no session for its token, check the joined session ID again and launch
nothing. With no adapter,
a seat that is not `starting` and that nobody holds stays a pending manual
start. A held seat that is not online is `joined` with no join command, unless
a host request failed against that occupant: it stays `failed` and its action
names the authenticated handoff, which needs no adapter. A missing adapter while a
`starting` request is pending leaves the seat `uncertain`
(`reason: host_adapter_missing`) with its pending token intact and names the
reconciliation command rather than `mail join`. A replacement
is an authenticated handoff by the seat's
own session, the colonel or the general at the observed generation; a joined
or stale session cannot take an online seat back. Rename online chats to the
live brief title with one group prefix and record an unavailable rename once
per occupant. See [records and readers](references/released-cli.md#records-and-readers).

### Consequences

- An interrupted opening resumes with only the missing start. An adapter that
  cannot answer leaves the seat `uncertain` instead of launching twice.
- Formation never substitutes a provider or model; the operator fixes the host,
  or changes or clears the seat's model or effort with `roster update`.
- The roster entry, not the opening plan, is the source of model, effort and
  primary workspace for both pickup and replacement.
- Retiring a seat refuses with `start_in_flight` while a live run holds that
  seat's start lock with a request pending, so no host start follows a
  retirement. A request left by a dead run does not block it.
- Schema 16 marks a pending request over its bound occupant as a possible
  replacement when an earlier build recorded no intent. An interrupted check of
  a hand-joined seat looks the same and is marked too; `--replace` clears it.
- A host without an adapter still works through the recorded `mail join`
  action, but such a seat stays `joined` until an adapter verifies it.
- The adapter is part of the trust boundary: it receives an allowlisted
  environment and its reply is checked, but a dishonest adapter can still
  misreport the model it started.

## Closing without a fence checker rests on the closer's statement

**Recorded:** 2026-12-21

**Principles:** CP-1 and CP-4 over CP-5. A statement is weaker than an observation, so the archive
calls it one.

### Context

`group close` required a root-owned checker to prove that no outside writer, such as a drain, could
still act for the group. Formation ships no checker, so on a host without one no version 2 group
could close, and its successor could not pick up the handoff.

### Decision

The operator decided on 2026-12-21 to stop requiring the checker. Without one, the closing seat
confirms in the inventory that no outside writer still works for the group at the suspended revision.
Formation takes the author and the time from its own record of the saved file. The closure reason
keeps them and says that this is a statement, not a verified observation.

An installed checker still decides. Only a missing checker directory under protected parent
directories counts as not installed. One that is incomplete, unprotected or fails refuses the close.
Every other close check is unchanged.

Shipping a checker was the alternative. It would have to know every tool that can write for a
group, and an administrator would have to install it on each host.

### Consequences

- A group can close on any host, and `verified` covers what Formation can see: seats, starts,
  leases, watches, requests, duties and reports.
- Cost: nothing outside Formation proves that drains are quiet. A wrong statement is on record with its
  author, but it does not stop a drain.

## An unused group closes on the general's word

**Recorded:** 2026-12-21

**Principles:** CP-3 over CP-4. A group with nothing in it needs no evidence that it is finished.

### Context

The operator opened a group by mistake. Closing it asked for a suspended revision and an inventory,
which a person at a terminal has no way to supply, for a group with no seat held and no work.

### Decision

The general may close an unused group with a plain confirmation. Unused is an allowlist: a group is
unused only when each of its rows is one that opening it or changing its plan writes. A finished
message or request is still use, because a group with a history deserves the full close.

- A planned seat start is not use while no host or attempt has touched it, because opening a group
  plans one for each seat.
- A roster record is not use while it holds what opening wrote: the seat's own unit, or the planned
  subject on that advisor's own seat. Any other value names a task.
- A unit is not use while it holds only what a plan writes. A private is always use, as it is in the
  full close.
- A start that a host was asked for keeps its row after its seat is removed, because nothing else
  would show it.
- A seat joined without a session counts as held until its history says that it was left.

A colonel's session cannot close this way. A joined seat makes the group used, so a colonel always
closes with an inventory. Where a valid fence checker is installed, it decides and the full close applies.

### Consequences

- A new table counts as use until someone classifies it, and a test fails until they do.
- Formation still cannot see outside writers. An unused group has no seat or task that would
  give one a reason to exist.
- Cost: an unused group that names a task in its roster still needs the full close.

## Legacy commands are removed at once, deviating from STD-01@7 §R35

**Recorded:** 2026-12-21

**Principles:** CP-3 over CP-2. One way to run a shift matters more than a softer change-over.

### Context

STD-01@7 §R35 keeps a removed command or flag accepted for one release, with a
warning, before it becomes a usage error. The version 2 commands and their
warnings are in no tagged release, and `card` and the old `roster` commands never
warn. Every legacy group is closed, so the old writers have nothing left to
write to.

### Decision

Remove the commands, arguments and settings in the
[retirement list](references/retirement.md) in one release, with no warning
release first. A removed command or flag fails as an unknown one, with exit 2 and
nothing written. A removed name used as a value is refused with exit 1. Two old settings, `FORMATION_ROOM` and
`holder = "admiral"`, still get a message, because an ignored setting gives none.
Closed legacy groups stay readable. The operator approved this on 2026-12-21.

### Consequences

- Cost: people who install from npm get no advance notice. The release notes
  must carry a complete table from each removed form to its replacement.
- A script that uses a removed form fails at once. Its owner has to look up the
  replacement in the changelog.
- `--cli-version` goes too, with no hidden or ignored form. The operator decided on
  2026-12-21 that Formation has one command line and no version switch.
- Cost: a session still working from the old skill text gets a usage error for the
  flag until it reloads the skill. Installed hooks never pass it and keep working.

## Warn before changing the default for unit list

**Recorded:** 2026-12-28

**Principles:** CP-1 over CP-4. Keep machine-readable results predictable across releases.

**Update, 2026-12-30.** The [seat decision](../standing-groups/4_decisions.md#a-seat-carries-its-unit)
withdraws the future switch to deployed units. The original warning and
its rationale below describe the released behavior.

### Context

Scripts can read definitions offline from `unit list --json`. A group query
also returns `units`, but each row describes an instance. A script looking up
`units[].name` could silently lose every name. Changing the default breaks the
public contract under STD-01@7 §R10 and §R35. The legacy room waiver covers
only the retirement list.

### Decision

Publish `unit kinds` for definitions first. For one release, keep bare
`unit list` compatible on stdout and warn on stderr with both explicit commands.
Keep `unit list --deployed` for group instances. Changing the default requires
a separate go from the general after the warning release.

### Consequences

Cost: callers that require empty stderr should switch to `unit kinds` as soon as
they upgrade. Clients spanning releases can keep using `unit list --deployed`
for instances. The meaning of `unit show` stays the same.

## Task References

- [#781](https://github.com/constellation-works/formation/pull/781) added the first version of this design.
- [#782](https://github.com/constellation-works/formation/pull/782) added the home database, `duty.toml` and durable evidence, as approved.
- [#898](https://github.com/constellation-works/formation/pull/898) made watches work in version 2 groups.
