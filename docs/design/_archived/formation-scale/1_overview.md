---
title: Formation — Scale
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-31
last_validated: 2026-12-10
status: Deprecated
feature: formation-scale
doc_role: overview
stage: building
next: "Try a divided shift; then build the chief-scoped roster apply (house division names are the operator's)."
type: design
summary: A shift takes any number of advisors and chiefs. Captains are segmented into divisions, each under a chief; the chiefs are peers and each talks to the admiral; a design can go to several advisors as a round; and no role is tied to a model.
tags: [formation-scale]
paths: ["plugin/skills/formation/**", "crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**"]
related_features: [0-formation, roster, delegated-authority, shift-messaging, watch, role-reference]
related_artifacts: []
---

# Formation — Scale

Replaced by companies and one colonel in [platoon-command](../../0-formation/1_overview.md). Its rules on models and design rounds moved [there](../../0-formation/references/released-cli.md#7-how-a-shift-works).

A shift today has one chief and at most one advisor, and every captain reports to that chief.
This design removes both limits. A shift staffs as many advisors as it needs, and a design task
can go to several of them at once as a round judged by the chief and approved by the admiral.
Past a certain number of captains the shift is segmented into divisions. Each division is a
chief and the captains under it. The chiefs are peers, and each talks to the admiral directly.
The design also separates a role from the model that fills it: a role names a duty, and any
model can hold it.

## 1. Motivation

The operator's direction has three parts: a formation has no limit on advisors or on chiefs, a
shift of fifty captains must be segmented, and no role is bound to a model.

One shift supplies the evidence. It ran one chief, five captains, two sergeants and three
advisors, and its chief recorded what strained:

| Observed | What it cost |
|---|---|
| Every fact that had to reach a second captain went through the chief | One ruling that bound four repositories took five outbound messages, then three more as findings came back |
| A captain raised a decision minutes after the admiral had ruled on it | The ruling was still queued in the captain's inbox |
| The chief mistyped a task id, and a captain repeated it | A retyped id is only as good as the typist |
| The chief's context was compacted once | The exact words of earlier rulings then came from a summary |
| Most chief turns relayed one captain's report to the admiral, one message per event | The admiral read every relay |
| A message to a seat in mid-turn waits, and nothing says when it was read | The chief could not tell a read order from an unread one |
| Four design tasks each went to two advisors | The chief retyped the rules of the round each time, and two of its sentences contradicted each other once |

The chief's own estimate was that five captains is workable and the limit is nearer eight than
fifty. What breaks first is the fan-out between captains through one seat.

The code already allows several chiefs in one room. Any seat with role `chief` may mail the
admiral, and a chief's request passes to him (`crates/formation-core/src/app/mail/send.rs`,
`crates/formation-core/src/app/request/rule.rs`). Grants already follow a chief's division:
`reach` in `crates/formation-core/src/app/grant/rule.rs` derives a chief's reach from the
reporting chain, and the grant views list it (see [2_design.md §5](2_design.md#5-grants-and-the-house-file)).
The request carry-over (`carry` in `crates/formation-core/src/app/request/change.rs`) hands an
orphaned request to the chief of the asker's division in the new roster, or to the admiral when
the asker is gone too.

## 2. Core Concepts

| Term | Meaning |
|---|---|
| **Division** | A chief and every seat that reports to it, directly or through a captain. The brief calls this a group. This design uses another word because every seat card already uses "group" for the shift's Scribe group and room |
| **Opening chief** | The chief whose chat the admiral typed the formation order in. It keeps the room: the roster, the house catalog, the start and the close. That is a duty, not a rank; the other chiefs do not report to it |
| **Reach** | The workspaces staffed beneath a chief. With several chiefs, each settles only inside its reach |
| **Span** | How many seats report directly to one chief. A house number; eight where the house gives none |
| **Round** | One design task given to two or more advisors in the same words, each writing alone, for the chief to choose a document for the admiral to approve |
| **Line-up example** | A table of models that have filled each role. It suggests and decides nothing |

## 3. At a Glance

The last column says whether a part is skill text or code, and whether it is built. Stages 1 and
2 are built in the skill and docs: advisors by number and the round (§1-§2), and no role bound
to a model (§9). Stage 3 is built in the skill and in code: the division skill text (§3, §4, §7
and §8), the chief's reach in grants, the `commands:` line on a chief's card, and the `CHIEF`
column and `--chief` filter on the request list. Stage 4 is built: `request open --binds` and
the cross-division path (§6.2), settlement mail to each joined recipient (§6.3), `ruling_exists` and
`--after` on open (§6.4), and carry-over to the asker's division chief or the admiral (§6.5).
The rest is not built, and the last column names it.

| Concern | Section | Change |
|---|---|---|
| Naming, staffing and routing for advisors | [2_design.md §1](2_design.md#1-advisors) | Skill; built |
| A round between advisors | [2_design.md §2](2_design.md#2-a-design-round) | Skill; built |
| Divisions, peer chiefs, the opening chief, the order and seat names | [2_design.md §3](2_design.md#3-divisions) | Skill; built in `units.md` and `role-chief.md`. The house file's standing division names: not built |
| Who the admiral hears from, and his one list | [2_design.md §4](2_design.md#4-who-the-admiral-hears-from) | Skill and code; built. The chief's presentation is in `role-chief.md`; the list's `CHIEF` column and `--chief` filter are in code |
| The growth path past the span of chiefs | [2_design.md §4](2_design.md#past-the-span-of-chiefs) | Not built |
| Grants and the house file per division | [2_design.md §5](2_design.md#5-grants-and-the-house-file) | Reach in `grant/rule.rs`: built. The day-grant rule in `role-chief.md`: built. Standing division names in the house file: not built |
| Requests inside a division and across two | [2_design.md §6](2_design.md#6-requests) | `request/`. Built: inside a division (`chief_ambiguous`), `--binds` and covering grants across bound workspaces (§6.2), settlement mail to each joined recipient (§6.3), `ruling_exists` and `--after` on open (§6.4), and carry-over to the asker's division chief or the admiral (§6.5) |
| Room, roster, mail, watches, records | [2_design.md §7](2_design.md#7-one-room) | Skill: built in `mail.md`, `role-chief.md`, `start.md` and `close-out.md`. Chief-scoped roster apply in `roster/`: not built |
| Start and close-out | [2_design.md §8](2_design.md#8-start-and-close-out) | Skill; built in `start.md` ("A divided start") and `close-out.md` ("A divided close") |
| No role bound to a model | [2_design.md §9](2_design.md#9-no-role-is-bound-to-a-model) | Skill and docs; built |
| The need behind each part, and what is untried | [2_design.md §10](2_design.md#10-the-need-behind-each-part) | — |

## Task References

No public issue or pull request is cited.
