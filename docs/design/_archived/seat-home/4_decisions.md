---
title: Formation — Seat home decisions
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-08
status: Deprecated
feature: seat-home
doc_role: decisions
type: design
summary: Standing rules for seat homes: no session writes a permission file, a permit follows standing authority and creates none, Formation renders allow lines only, a home is its own folder outside every checkout, and Formation keeps no knowledge in a home.
tags: [seat-home]
paths: ["crates/formation-core/src/app/grant/**"]
related_features: [delegated-authority, rule-catalog, seat-folder]
related_artifacts: []
---

# Formation — Seat home decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The operator approved the five entries below with the [design](2_design.md) on 2026-12-08. Each is a standing rule: it settles cases the design has not seen.

## No session writes a permission file

**Recorded:** 2026-12 · the seat-home design proposal

### Context

The request was for Formation to write each provider's permission file when a shift starts. A shift is started by the chief, which is a seat. A seat that writes permission files, its own or another's, widens what sessions may do without the operator having read the change. The alternative was to let the chief apply and show the operator the diff in its chat.

### Decision

Only the operator's own terminal command changes a file that sets what a session may run, reach or load. No command a seat is meant to run writes one, and nothing a seat can enter, a day grant, a request or a room record, is an input to it. A seat may check a home. This holds for every later file of that kind and every later provider.

### Consequences

- The start procedure reads homes and never writes them, so a home that is out of date is reported, not repaired.
- A change to what seats may run takes two acts of the operator's: the catalog diff and the apply.
- Cost: the operator runs one more command after each catalog change, and until he does, seats start without their homes. The guard against a session running the command is one a session can get past, so the rule is kept by instruction, by the host's own protection of its files and by the check, not by a lock.

## A permit follows standing authority and creates none

**Recorded:** 2026-12 · the seat-home design proposal

### Context

A grant and the host permission for the same act were two records, and they drifted: seats were refused acts they had been granted. The opposite drift is worse: a permission that outlives the grant it was given for. The alternatives were to derive permissions from grants with no second record, or to keep the two unrelated.

### Decision

A permit that serves a decision names the grant class it serves and is rendered only where a standing entry of the catalog gives the rank that class. A built-in default that the resolver decides from the day's roster, such as the captain's `repair` where no sergeant is present, is not a standing entry: a home is rendered from the catalog file alone, so such a default counts only once a house grant names the rank. A permit never counts as authority: no command reads one to decide who may settle anything. A later record that lets the host do something for a seat is tied to standing authority the same way.

### Consequences

- Withdrawing a standing grant withdraws its generated permissions at the next valid, confirmed apply. If it was the permit's final matching standing grant, the operator removes the permit in the same catalog edit; otherwise validation refuses the catalog and the old file remains on disk until a valid apply.
- A permission cannot be given to a rank that holds no standing grant for the act, and a day grant brings no permission with it.
- A captain's permit for `repair` needs a house grant of `repair` to the captain rank. It renders the same whether or not the day's lineup has a sergeant, and without the grant `house check` refuses it.
- Cost: an act granted for a day still meets the host's prompt, which is the friction this feature exists to remove, kept for day grants on purpose. On a day with no sergeant the captain holds `repair` by default and still meets the host's prompt unless the house granted it. A permit with no class is tied to nothing, and only the operator's reading of the diff judges it.

## Formation renders allow lines only

**Recorded:** 2026-12 · the seat-home design proposal

### Context

A provider's settings hold much more than an allow list: deny rules, permission modes, classifier configuration, sandbox and approval policy, hooks, environment, trust in folders and servers. Once Formation writes one settings file, each of these is one more key away. The alternative was to let the catalog carry any key a house wants.

### Decision

In a provider's settings Formation writes what lets a named command or tool run and what directories a home reaches, and nothing else. It never writes a rule that denies, a mode, a classifier or sandbox setting, a hook, an approval of a folder or server, a secret, or any user-level or managed file. A request to render another key is decided against this entry first.

### Consequences

- The files Formation owns can be read in one glance and compared byte for byte.
- The operator's own safety settings are never Formation's to change or to get wrong.
- Cost: a house cannot use Formation to tighten a seat, for example with a deny rule for one rank. That stays a hand edit in a file Formation does not check.

## A home is its own folder, outside every checkout

**Recorded:** 2026-12 · the seat-home design proposal

### Context

Seats took their configuration from the checkout they were started in, so it differed by accident and was shared by every seat there. The alternatives were to write into each checkout, to give each seat a worktree, or to key a folder by seat name.

### Decision

Per-seat host configuration lives in a standing folder for one rank in one workspace, outside every repository work tree, and a seat reaches its repository as an added directory. Formation never writes configuration into a checkout. A later kind of per-seat host file goes in the home.

### Consequences

- What a seat may run and reach is the same wherever the day's lineup starts it.
- The provider's app shows one project per home, with that rank's sessions from every shift.
- Cost: a seat no longer starts inside its repository, so whatever the host loads from a checkout by itself, its instruction file, its skills, its repository features in the app, must be reached another way or is lost. This is unverified and is the first thing the trial checks.

## Formation keeps no knowledge in a home

**Recorded:** 2026-12 · the seat-home design proposal

### Context

The request suggested that agents use the home to accumulate knowledge. Lessons, handoffs, rules and a seat's working files each have a record already. A notebook in the home would be one more, read by one rank on one host. The alternative was a notes file per home.

### Decision

Formation writes only generated files into a home and reads nothing else there. What a provider keeps by launch folder, its session history and its memory, is the provider's and is left alone. What a seat learns goes to the record its subject already has. A notebook is reconsidered only when seats are seen keeping something that fits none of those records.

### Consequences

- A home can be rebuilt from the catalog at any time with nothing lost.
- A rank in a workspace still builds a memory of its own where the provider keeps one, with no work by Formation.
- Cost: that memory is unreviewed, exists for one provider and is invisible to the other seats, and Formation offers nothing to carry it between providers or hosts.

## Task References

No public issue or pull request is cited.
