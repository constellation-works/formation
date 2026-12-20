---
title: Formation — Platoon command decisions
owner: codex
created_date: 2026-12-19
updated_date: 2026-12-20
status: Draft
feature: platoon-command
doc_role: decisions
type: design
summary: Standing choices for delegation, accountability and temporary help in a group.
tags: [platoon-command]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [0-formation, formation-scale, roster, seat-card, delegated-authority, watch, shift-messaging]
related_artifacts: []
---

# Formation — Platoon command decisions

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
See [storage and duty contracts](2_design.md#one-store-per-formation-home).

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

## Task References

- Pending public reference for the initial design review.
