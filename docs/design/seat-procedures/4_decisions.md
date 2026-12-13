---
title: Seat procedures — Decisions
owner: codex
created_date: 2026-12-13
updated_date: 2026-12-13
status: Draft
feature: seat-procedures
doc_role: decisions
type: design
summary: Standing boundaries for procedure evidence, history and house-specific policy.
tags: [seat-procedures]
paths: []
related_features: [roster, rule-catalog, delegated-authority]
related_artifacts: []
---

# Seat procedures — Decisions

## Claims and independent observations remain distinct

**Recorded:** 2026-12 · high-level design approval
**Principles:** CP-1 over CP-4: a convenient claim must not masquerade as independent evidence.

### Context

Treating all checkmarks as equivalent would make a claimant's assertion indistinguishable from an observation. An alternative is a single completion flag for all evidence.

### Decision

Keep claims reported and independent observations verified, with provenance and explicit unsuccessful states. A requirement specifies which evidence can satisfy it.

### Consequences

- Readers can tell what was observed and by whom.
- Cost: more state and independent access or reviewer time are needed for verified checks.

## Preserve obligations and history across change

**Recorded:** 2026-12 · high-level design approval
**Principles:** CP-1 over CP-4: preserving an auditable denominator costs storage and work.

### Context

A seat can disappear, be replaced, or receive a new procedure while a shift is open. An alternative is to recompute a single completion flag from live participants.

### Decision

Resolve from the roster, bind attempts to incarnation and revision, and preserve retired evidence and closed phase snapshots. New or changed obligations need their own evidence.

### Consequences

- Missing work remains visible and a replacement cannot inherit another occupant's checks.
- Cost: reload and storage must track versions, attempts and historical plans.

## Keep house policy at the edge

**Recorded:** 2026-12 · high-level design approval
**Principles:** CP-7 over CP-4: a generic mechanism costs configuration for each house.

### Context

Workspace health and epic handoff are useful trials, but hardcoding their rules would couple Formation to external tools and one house's practices. An alternative is to embed those policies and execute catalog scripts.

### Decision

Keep procedure definitions in house configuration and use registered readers or distinct reviewers; never execute arbitrary catalog scripts or treat procedure text as authority.

### Consequences

- Other houses can select different obligations while existing grants remain authoritative.
- Cost: each house must configure its own procedures and provide suitable trusted readers or reviewers.

## Task References

No public issue or pull request is cited.
