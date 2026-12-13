---
title: Seat procedures — Overview
owner: codex
created_date: 2026-12-13
updated_date: 2026-12-13
status: Draft
feature: seat-procedures
doc_role: overview
stage: designing
next: Review the detailed contract and approve implementation.
type: design
summary: Reloadable role procedures make startup and closing obligations visible for every rostered seat.
tags: [seat-procedures]
paths: []
related_features: [roster, rule-catalog, delegated-authority]
related_artifacts: []
---

# Seat procedures — Overview

Seat procedures are a proposed, reloadable house catalog contract for startup and closing work. They make each rostered seat's obligations and evidence visible, including work a missing seat or a missing workspace has not completed. This design is not implemented yet.

## 1. Motivation

Instructions in role prose do not give the room a reliable denominator or distinguish a claim from an independent observation. A replacement session must not inherit its predecessor's completion, and a catalog edit must not erase history. A controlled incomplete close still lets a shift hand unfinished work to a named owner.

## 2. Core Concepts

- **Step:** a stable, shared definition with instructions and a required evidence kind.
- **Plan:** ordered obligations resolved from a role, phase and seat's explicit workspace assignments.
- **Incarnation:** one occupant's tenure in a seat; attempts belong to that tenure.
- **Evidence:** a claim or independent observation attached to a specific obligation and attempt.
- **Incomplete close:** a durable handoff of unresolved obligations, distinct from clean completion.

## 3. At a Glance

| Concern | Document | Task |
|---|---|---|
| Catalog, plans, lifecycle, evidence and gates | [Design](2_design.md) | No public reference yet |
| Standing choices and trade-offs | [Decisions](4_decisions.md) | No public reference yet |

## Task References

No public issue or pull request is cited.
