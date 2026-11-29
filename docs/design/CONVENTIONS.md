---
title: Design Doc Conventions
owner: claude
created_date: 2026-11-24
updated_date: 2026-11-29
status: Accepted
type: design
summary: How feature design docs under docs/design are laid out, named and tracked.
---

# Design Doc Conventions

Formation follows [STD-06@5](../standards/STD-06-design-docs-and-feature-tracking/STD-06.md)
for design docs and feature tracking.

## 1. Folder layout

Start every feature with an [overview](_templates/1_overview.md), a
[design](_templates/2_design.md) and a [decisions file](_templates/4_decisions.md).
The decisions file can start empty. Add a [vision](_templates/3_vision.md) when
there are open questions or future directions to record.

```
docs/design/<feature>/
├── 1_overview.md     what and why
├── 2_design.md       how it works today; ends with Concerns & Honest Limitations
├── 3_vision.md       optional open questions and directions, labelled as speculation
├── 4_decisions.md    titled decisions with Context · Decision · Consequences (Cost:)
├── specs/            one prescriptive mechanism contract per file
└── references/       glossary and other lookup docs
```

Start a feature by copying the scaffold:

```sh
feature=example-feature
mkdir -p "docs/design/$feature"
cp docs/design/_templates/1_overview.md \
   docs/design/_templates/2_design.md \
   docs/design/_templates/4_decisions.md \
   "docs/design/$feature/"
```

Folder names are lowercase, hyphenated and singular. Use only the numbered
files above at the top level. Add `specs/` for mechanism contracts and
`references/` for lookup material as needed.

## 2. Frontmatter and sections

Every numbered doc keeps the frontmatter from `_templates/` (`title` equals
the H1, `status` is `Draft` until reviewed, then `Accepted`; `doc_role`
matches the filename). The entry document also carries the delivery `stage`
and `next` step. Keep `next` to one short line and name the task when one
exists. Run `make feature-board` after changing either field. A
document that cites public tasks ends with a **Task References** section.

The scaffolds carry `YYYY-MM-DD` placeholders in `created_date` and
`updated_date`. When you copy one, replace both with the date the document
is created. On later content edits, change only `updated_date` and leave
`created_date` as written.

## 3. What earns a decision entry

A decision enters `4_decisions.md` through one of two doors:

1. **It explains surprising code** — name the file and symbol in
   `**Code anchors:**`.
2. **It governs future decisions** — a standing rule a reader can apply to a
   case nobody has seen yet.

Either way it names a real alternative and a non-trivial `Cost:`. Everything
else is design prose in `2_design.md`. A departure from an adopted
constellation standard is always a decision entry, citing `STD-nn@<version> §Rn`.

## 4. Links and ids

Link to repository files with relative paths. Cite public issues and pull
requests with a phrase describing the change. Use placeholders in examples
and help text. Private task IDs belong in the tracker.
