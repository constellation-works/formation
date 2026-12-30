---
title: Formation — Vision
owner: codex
created_date: 2026-11-16
updated_date: 2026-12-30
status: Draft
feature: 0-formation
doc_role: vision
type: design
summary: How teams can change between shifts without losing the reason for a decision.
tags: [0-formation]
paths: ["crates/formation/**", "crates/formation-core/**", "crates/formation-store/**", "plugin/skills/formation/**"]
related_features: [standing-groups, delegated-authority, rule-catalog, shift-messaging, watch, mail-log, terminal-output, setup]
related_artifacts: []
---

# Formation — Vision

> Standing groups are designed but unbuilt. [Current behavior](2_design.md#today) · [Usage](../../usage.md)

## The outcome

An operator can return after a change of staff and find out what needs a
decision, why it matters and who can act. A new team can join without
reading every earlier conversation. The person leaving can see which
questions still depend on them.

As more people and sessions work together, routine reports should reach
the seats that can use them. Repeated reports about the same event should
take less attention. A rare request that only the operator can answer
must remain visible even when nobody has needed that route for months.

Formation carries directions, questions and reports between the participants
the operator chooses. Decisions about adding projects or ending an effort
stay with people. The usefulness of a route never gives its recipient
permission to act.

## Open questions

- How can a seat signal that a report helped without creating more work?
- Which messages must always arrive even if similar ones usually go unread?
- What should a newly added workspace learn from related work without
  exposing another team's correspondence?
- When should a quiet route be tried again, and who decides?

## References

- [Project overview](1_overview.md)
- [Earlier decision on Formation's role](../_archived/0-formation/4_decisions.md#formation-is-the-channel-and-adds-or-removes-no-node)

## Task References

- No public reference yet.
