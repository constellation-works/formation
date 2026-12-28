---
title: Formation — Delegated authority decisions
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-28
status: Draft
feature: delegated-authority
doc_role: decisions
summary: Standing rules for the authority record: one keeper writes it, no seat widens its own authority, and a request binds every workspace it names.
---

# Formation — Delegated authority decisions

Record non-obvious decisions here by title. Task references carry provenance; superseded decisions remain in place so their original reasoning stays legible. See [CONVENTIONS.md §3](../CONVENTIONS.md#3-what-earns-a-decision-entry) for the admission rule and required `Cost:` line.

The three entries below belong to the [proposal of 2026-12-27](2_design.md#proposed-one-keeper-for-the-authority-record-and-bound-targets). The keeper and own-authority rules are built. Binding the request target remains proposed and is not built. Each entry is a standing rule: it settles cases the design has not seen.

## The authority record has one keeper

**Recorded:** 2026-12 · pull request #1105
**Code anchors:** `crates/formation-core/src/app/roster/keeper.rs::require`
**Principles:** `CP-3`; `CP-1 over CP-9`: a seat the general spoke to still goes through the colonel.

### Context

Four commands write the grant record: `grant add`, `grant withhold`, `grant revoke` and `house load`. Two asked for the general or the opening colonel, and two accepted any joined seat. A seat refused on one could reach the same effect through another. The alternative was to keep the open commands and rely on the `self-entered` mark and the colonel's log, which is how the feature was approved.

### Decision

Every command that writes the grant record, which is the group's grants and withholds and the house catalog, is run by the keeper: the general from a terminal, or the opening colonel. Recording the general's answer to a `grant` request is such a write. A later command that writes the grant record takes the same check before it ships. Formation checks who writes and never the source the writer cites, because the only source it could verify is the general's own terminal act.

### Consequences

- A refusal on one write command cannot be passed by another, because all of them share one check.
- A seat that the general gives authority in its own chat opens a `grant` request, and the colonel enters the grant once he has answered it.
- The roster, which sets each seat's reach, is a separate record that a colonel writes. This rule does not move it.
- Cost: a grant the general gives outside the colonel's chat does not take effect where he gave it. He says it again to the colonel or enters it from a terminal.

## No seat widens its own authority

**Recorded:** 2026-12 · pull request #1105
**Principles:** `CP-1 over CP-4`: the general's own act is asked for where the writer is the one who gains.

### Context

The catalog keeps two classes ungrantable because either would let a seat widen its own reach. A day grant entered by the seat that gains from it did the same thing on that seat's report of the general's words, with a mark to be read afterwards. With one keeper, the only seat left that could do so is the opening colonel, whose reach is the whole group. The alternative was to keep the approved behaviour: the grant takes effect at once and is marked `self-entered`.

### Decision

A write to the grant record by a seat is refused when it would leave that seat settling something it did not settle before, whichever command makes it: an entry for its seat or rank, a revoke of a withhold that binds it, or a catalog load that drops one. Only the general, from a terminal, widens the seat that keeps the record. The test is what `grant check` answers for the writer before and after the change, in every class and workspace, so a later write command is covered without a rule of its own. A seat's listed lines are not the test, because one `all` line can hide a change in a single workspace.

### Consequences

- `self-entered` no longer arises for a grant. The field stays for stored records.
- The colonel still records grants for other seats at once, as a relay.
- A roster change is not under the test. It can widen a colonel only in a group with more than one, and the test applies to it unchanged if that is wanted.
- Cost: the general types one command at a terminal each time he wants the colonel itself to hold more. Saying it in the colonel's chat is no longer enough.

## A request binds every workspace it names

**Recorded:** 2026-12 · pull request #1105
**Principles:** `CP-8`: an instruction to repeat the target became a rule of the command; `CP-3`.

### Context

A request had a target workspace and a list of bound workspaces, and settlement read only the list. `--binds` replaced the default, so a request could concern one workspace and be settled under authority in another. The shipped reference told askers to repeat the target. The alternative was to add the target at the settlement check and leave `open` alone, which also checks a target the asker never named: the asker's own workspace, or `all` for a seat without one.

### Decision

The workspace a request names as its target is always among its binds, and settlement checks every one of them. A workspace the asker did not name is not bound: with `--binds` and no `--workspace`, the first bound workspace is the target. A later field that names a workspace a request concerns is bound the same way.

### Consequences

- One stored list says what is checked, who hears the settlement and what `request show` prints.
- A request from an earlier build is checked for its target at settlement, and one whose target is `all` goes to the general.
- Cost: with `--binds` alone, a request is listed under the first workspace it binds and no longer under the asker's own, so a reader who sorts requests by target finds a cross-repository ask under the other repository.

## Task References

- Pull request #1105 proposed the keeper rule, the own-authority refusal and bound request targets.
