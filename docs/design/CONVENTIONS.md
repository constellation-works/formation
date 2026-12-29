---
title: Design Doc Conventions
owner: claude
created_date: 2026-11-24
updated_date: 2026-12-27
status: Accepted
type: design
summary: How feature design docs under docs/design are laid out, named and tracked.
---

# Design Doc Conventions

Formation follows [STD-06@7](../standards/STD-06-design-docs-and-feature-tracking/STD-06.md)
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
├── 3_vision.md       optional: the outcome the work heads toward, then open questions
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

### The project design

[`docs/design/platoon-command/`](platoon-command/1_overview.md) is the design for Formation as a whole.
Its entry doc carries `id: DS-00`. It follows the scaffold above with these differences:

- `3_vision.md` is required. It gives the high-level picture Formation is striving towards,
  then open questions and references. It does not say how, for whom or by what measure;
  those belong in the overview and the design.
- Its `1_overview.md` maps every feature folder once. A change that adds, archives or
  renames a feature folder updates that map in the same pull request.
- Where a feature design owns a mechanism, the project design links to it and does not
  restate it.

A feature design adds `3_vision.md` when its shape is not settled, in the same form. No
vision carries a Prior Work or What May Be Distinctive section.

Feature designs are to carry ids `DS-01` onward in the order they began. Those ids are
not assigned yet.

## 2. Frontmatter and sections

Every numbered doc keeps the frontmatter from `_templates/` (`title` equals
the H1, `status` is `Draft` until reviewed, then `Accepted`; `doc_role`
matches the filename). The entry document also carries the delivery `stage`
and `next` step. Keep `next` to one short line naming the concrete next step;
identify its task only with a public issue or pull request, or use a
placeholder while no public reference exists. Run `make feature-board` after
changing either field. Every numbered doc ends with a **Task References**
section listing cited public issues or pull requests as plain text, with a
verb phrase describing what each did. Use a placeholder when no public
reference exists.

The scaffolds carry `YYYY-MM-DD` placeholders in `created_date`,
`updated_date` and `last_validated`. When you copy one, replace the first two
with the date the document is created. Set `last_validated` to the date you
checked the document against the code, or remove it if you have not. On later
content edits, change `updated_date` and leave `created_date` as written.

## 3. What earns a decision entry

A decision enters `4_decisions.md` through one of two doors:

1. **It explains surprising code** — name the file and symbol in
   `**Code anchors:**`.
2. **It governs future decisions** — a standing rule a reader can apply to a
   case nobody has seen yet.

Either way it names a real alternative and a non-trivial `Cost:`. Each entry
also has a `**Principles:**` line naming the canon principles that decided it
and any trade-off, as required by STD-06@7 §R16. Everything else is design
prose in `2_design.md`. A departure from an adopted
constellation standard is always a decision entry, citing `STD-nn@<version> §Rn`.

## 4. Links and ids

Link to repository files with relative paths. Private Orbit task IDs (`ORB-*`)
belong in the tracker and MUST NOT appear in tracked files;
`scripts/check-private-task-ids.sh` enforces this outside the vendored
`docs/standards/` tree. Cite public issues and pull requests with a phrase
describing the change. Do not copy live task counts from the tracker. Use
placeholders in examples and help text.
