---
title: Formation — Rule catalog decisions
owner: claude
created_date: 2026-12-07
updated_date: 2026-12-21
last_validated: 2026-12-07
status: Accepted
feature: rule-catalog
doc_role: decisions
type: design
summary: Standing rules for the catalog: a direction lives in the record chosen by what it binds, a rule instructs and never permits, a new rule disposes of every rule it overlaps, and only the admiral's words make a rule.
tags: [rule-catalog]
paths: ["crates/formation-core/src/app/grant/**"]
related_features: [delegated-authority, role-reference]
related_artifacts: []
---

# Formation — Rule catalog decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The operator approved the four entries below with the [design](2_design.md) on 2026-12-07. Each is a standing rule: it settles cases the design has not seen. The overlap entry below governed the planned stage 2 check; stage 2 is won't-build (admiral, 2026-12-19), so no command enforces it and the entry stands as the design record.

## A direction lives in the record chosen by what it binds

**Recorded:** 2026-12 · the rule-catalog design proposal

### Context

The operator's standing directions were spread over grants, house-file prose, notes-store entries of several kinds, standards and instruction files. The same direction could be written in two of them, and a seat could not tell which one held. The alternative was one store for every kind of direction.

### Decision

What a direction binds decides its record. Who may decide is a grant. How a rank or seat acts in a shift is a rule. A value the skill reads is a house setting. How code or documents are written is a standard. The operator's taste in any session is a preference. A seat's own finding is a lesson. A direction for every session in one repository is that repository's instruction file. A later kind of direction is placed by the same question before a new record is invented.

### Consequences

- Each direction has one home, and a seat knows where to look by what it is about to do.
- A rule's `source` may point at a decision entry; the entry holds the words and the rule holds the consequence.
- Cost: several stores remain, and a direction that binds both seats and every session in a repository must be split in two or placed by its stricter half.

## A rule instructs and never permits

**Recorded:** 2026-12 · the rule-catalog design proposal

### Context

Rules and grants sit in one catalog and are entered the same way. A sentence such as "a sergeant may land" could be recorded as a rule, and a seat could read it as authority. The alternative was to let a rule carry a class and count in the authority check.

### Decision

Only grants and withholds answer whether a seat may settle something. No command reads a rule as authority, and a rule cannot widen a grant's limit. A rule may say how a granted class is used. This holds for every later record kind the catalog gains.

### Consequences

- The authority check keeps one input and one answer per seat, class and workspace.
- A direction that changes who may decide and how they act becomes a grant and a rule, in one diff.
- Cost: a direction recorded under the wrong kind has no effect and nothing reports it, because a machine cannot tell a permission from an instruction by its wording.

## A new rule disposes of every rule it overlaps

**Recorded:** 2026-12 · the rule-catalog design proposal

### Context

A replaced direction stayed in force in prose because nothing tied the new one to it. A machine cannot judge contradiction. It can find rules on the same subject for overlapping seats and workspaces. The alternatives were a warning, a model's comparison of wording at record time, or letting the narrower of two rules win without a word, as grants do.

### Decision

A rule is recorded or loaded only when every rule in force that shares a subject, a seat and a workspace with it is named as superseded, as replaced within the new rule's scope, or as standing beside it. An unexplained overlap is refused, in the command and in the catalog load alike, and so is a replacement whose scope does not fit its word. No rule yields to another by specificity alone. This applies to every later way a rule can enter and to every later dimension of scope.

### Consequences

- Whoever records a direction is shown the earlier ones on its subject at that moment.
- A catalog cannot be loaded with two unexplained rules on one subject for one seat in one workspace.
- Rules on one subject for different workspaces need no word about each other, and a workspace's exception to a wider rule is a recorded fact.
- Cost: recording a rule on a crowded subject takes one `beside` per neighbour, and a `beside` shows that the overlap was seen, not that it was weighed.

## Only the admiral's words make a rule

**Recorded:** 2026-12 · the rule-catalog design proposal

### Context

Seats form practices of their own, and a chief directs its units. Either could have been allowed to enter rules. A list that mixes the admiral's directions with agents' practices would make every rule's standing a question.

### Decision

A rule records a direction the admiral gave, entered by him or by the seat that heard it first-hand, with where and when. A seat's own practice is a lesson or an order on a record, and becomes a rule only on his word. A day rule becomes standing only through the catalog change he approves.

### Consequences

- Every rule on a seat's list has the same standing, and its source can be checked.
- Cost: a practice every seat already follows stays outside the catalog until the admiral says it, and Formation cannot verify that he did.

## Rules on a terminal are a page, not a table

**Recorded:** 2026-12 · after the operator found the list hard to read

### Context

`rule list` printed one line of about 300 characters for each rule. On a terminal each line wrapped at the left edge, and every row repeated the same audience and origin. STD-01 §R14 and §R37 describe human tables: one line per record, cut to fit. A rule cut to fit is not the rule.

### Decision

On a terminal, `rule list` prints sections of text: the rules under the subject they are about, each in full. STD-01 §R14 and §R37 do not apply, because this is not a table. The piped list and JSON do not change, and the size warning of `house load` still measures the piped list, which is what a seat reads.

The other lists stay tables:

| List | Why it stays |
| --- | --- |
| `grant list` | A reader compares seats, classes and workspaces down the columns. Only `LIMIT` is long, and a grant's first question is who holds what |
| `request list` | It answers which requests are open and who holds them. `request show` prints the whole ask and its options |
| `watch list` | It has no long text |

### Consequences

- `rule list` has two human forms. A test pins both.
- Cost: `grant list` still cuts a long limit on a terminal, and no `grant show` prints it whole. The piped list and JSON do.

## Task References

No public issue or pull request is cited.
