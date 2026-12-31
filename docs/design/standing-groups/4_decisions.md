---
title: Formation — Standing groups decisions
owner: codex
created_date: 2026-12-30
updated_date: 2026-12-31
status: Draft
feature: standing-groups
doc_role: decisions
type: design
summary: Three accepted choices about operator confirmation, explicit grants and the location of assignment facts.
tags: [standing-groups]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [0-formation, delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation — Standing groups decisions

> This design is unbuilt. An [initial macOS trial](2_design.md#macos-trial-december-2026) passed for the window and password check; app terminal panel, SSH, long lists, Linux and a session with screen control remain untried. [Current behavior](../0-formation/2_design.md#today)

[Overview](1_overview.md) · [Design](2_design.md)

## A standing grant needs the operator's presence

**Recorded:** 2026-12-30 · Accepted, subject to a successful trial

**Principles:** CP-1 over CP-4. Showing the exact decision is worth a separate confirmation. CP-8 requires evidence before relying on it.

### Context

A session can run a terminal command. A password prompt alone can appear
without the person ever seeing the rights being requested. A signed commit
would require each installation to provide an appropriate signing key and
a way to require a person's presence.

### Decision

Show the entire proposed list in a window owned by Formation. The operator
can accept the displayed set in one action or cancel. Ask the operating
system to verify the person by password or fingerprint. Store the confirmed
statements together, bound to the content shown. Require the same protection
for any future right that survives a shift.

### Consequences

- The [trial](2_design.md#8-build-order) and security review must establish
  that the mechanism works before relying on it for STD-05 §R21. The
  [initial macOS trial](2_design.md#macos-trial-december-2026) passed for
  the window and password check on 2026-12-31; app terminal panel, SSH,
  long lists, Linux and a session with screen control remain untried, and
  [the earlier retirement](../_archived/0-formation/4_decisions.md#retire-standing-grants-and-the-std-05-r21-waiver)
  remains in effect in the released CLI.
- Cost: without a trusted display and system check, the operator has to
  enter day grants each shift. A terminal-only session cannot confirm.

## No unit carries a right

**Recorded:** 2026-12-30 · Accepted

**Principles:** CP-1 and CP-3. Every decision must have a single, inspectable source of authority.

### Context

Keeping default rights for shipped units while starting custom units with
none would make two positions with identical duties behave differently.
An editor assigned a familiar title might unexpectedly gain permission to
publish work.

### Decision

Every right requires a standing or day grant. The same test applies to
a new shipped unit, a custom unit and the lead. A rule, duty, reporting
relationship or message cannot supply a missing grant.

### Consequences

- A seat can trace its decision to the applicable entry and limit.
- Cost: a new group sends decisions to the operator until grants are in force.

## A seat carries its unit

**Recorded:** 2026-12-30 · Accepted

**Principles:** CP-7 and CP-3. Keep one account of who owns the work.

### Context

Keeping a separate deployed unit would require two records to agree about
the commander, workspace, scope and provider whenever the assignment changes.

### Decision

Keep unit definitions. Store deployment facts on the commander's seat and
derive the reporting structure from seats. Retain assignment identity and
history through a change of occupant. Read older deployments in their original
form.

### Consequences

- Bare `unit list` continues to show definitions. `roster list` shows
  seats at work. The [planned change of default](../0-formation/4_decisions.md#warn-before-changing-the-default-for-unit-list)
  is withdrawn. The existing warning remains until the command transition.
- Cost: an empty deployment has no separate identity. Represent a position
  awaiting its first occupant as a planned seat.

## A narrower text replaces a wider one only by name

**Recorded:** 2026-12-30 · Proposed

**Principles:** CP-1 and CP-3. Keep every change to the effective instructions visible.

### Context

Two files can use the same id for unrelated duties. Matching the id alone
would silently discard an instruction, including one added by an upgrade.

### Decision

Require an explicit source and id for a replacement and show that source
to each affected seat. Apply the [resolution rules](2_design.md#2-which-text-applies)
to future duty and rule sources too.

### Consequences

- Cost: a missing replacement can leave two conflicting instructions for
  the operator to resolve.

## A group file is read only where it was registered

**Recorded:** 2026-12-30 · Proposed

**Principles:** CP-1 over CP-4. An explicit registration protects seats from instructions in unrelated checkouts.

### Context

Searching parent directories would spare an initial setup step but could
load a file from another team.

### Decision

Only a registered path may supply group instructions. A working directory
can select among registered groups. It cannot register one.

### Consequences

- Cost: after a move the operator must update the registration.

## Task References

- No public reference yet.
