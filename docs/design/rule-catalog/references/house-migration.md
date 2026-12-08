---
title: Formation — Rule catalog, house file migration
owner: claude
created_date: 2026-12-07
updated_date: 2026-12-07
last_validated: 2026-12-07
status: Accepted
feature: rule-catalog
doc_role: reference
type: design
summary: Every direction in the operator's house file, read on 2026-12-07, placed as a rule, a grant, prose that stays or a line the skill already covers.
tags: [rule-catalog]
paths: []
related_features: [delegated-authority, role-reference]
related_artifacts: []
---

# Formation — Rule catalog, house file migration

[Overview](../1_overview.md) · [Design](../2_design.md)

This table places every direction in the operator's house file as it was read on 2026-12-07 (245 lines, 16,093 bytes). The house file is in the operator's own repository and holds his words; this table describes each direction in neutral terms and quotes none. The ids and subjects are proposals. The operator's migration diff is the record. Every rule below is for `all` workspaces: the house file gives no direction for one workspace only.

| Placement | Meaning | Count |
| --- | --- | --- |
| Rule | Becomes a rule in the house catalog | 29 |
| Grant | A grant already says it; the prose goes | 2 |
| Prose | Stays in the house file: a setting, vocabulary, history or a pointer | 11 |
| Skill | Dropped from the house file: the skill already does it for every operator | 8 |

## Opening and levels

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 1 | The order of sources: the admiral's current words, the house file, the skill's defaults | Skill | The start procedure states it |
| 2 | The rank names, their earlier names and when each was renamed | Prose | Vocabulary and history |
| 3 | The retired second copy of the skill | Prose | History; can be deleted |
| 4 | Unit level and command level; "squad" names a size | Prose | Vocabulary |

## Where the shift lives

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 5 | Which workspace holds the shift's records | Prose | A setting |
| 6 | Each record is filed with the seat's own crew and orchestrator | Skill | The start procedure's filing step |
| 7 | A session's own record carries the tag that keeps drains off it | Rule | `records-no-drain` · `all` · `records` |
| 8 | The notes-store project, and one group a day across repositories | Prose | A setting |
| 9 | Short aliases for long workspace names | Prose | A setting |
| 10 | A unit starts in its own repository's folder; the fallback when the host refuses | Rule | `unit-own-repository` · `chief` · `staffing` |
| 11 | The umbrella's tracker server is served with operator access, which widens no grant | Prose | A fact of the host. The second half is the skill's authority rule |
| 12 | The tracker server configuration file is the admiral's to write | Rule | `host-config-admirals` · `all` · `host-config` |
| 13 | How to reach the owner host when the tool cannot | Prose | A pointer to a runbook |

## Models and effort

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 14 | The model and effort for each rank | Prose | A setting, as a table |
| 15 | The advisor writes every design | Rule | `advisor-writes-designs` · `chief` · `design` |
| 16 | A day opened in the advisor's model says so once and hands the chief seat over | Rule | `opening-session-hands-over` · `chief` · `staffing` |
| 17 | How a model list after a unit is read, and which model a sentry always runs | Rule | `model-list-reading` · `chief` · `staffing` |
| 18 | A chief below the chief's model staffs no captain and tells the admiral | Rule | `chief-model-floor` · `chief` · `staffing` |

## The chief and the advisor

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 19 | The chief is the captain of the coordination workspace | Grant | The chief's `ship`, `land` and `repair` entries for that workspace. One line of prose stays for the attention it owns |
| 20 | The admiral is brought only what is left: settle what you can, ask the advisor, bring the rest with one recommendation | Rule | `admiral-gets-remainder` · `chief` · `escalation` |
| 21 | Requests go to the chief first | Skill | Request routing |
| 22 | Issues from a seat the admiral is talking to go to the chief first | Skill | Request routing and the authority reference |
| 23 | The chief wakes every few hours, reviews recent merges for shortcomings and raises them to the advisor | Rule | `chief-wake-review` · `chief` · `wake` |
| 24 | The chief records its own major decisions, not only the admiral's | Rule | `chief-records-decisions` · `chief` · `records` |
| 25 | A design is written in a worktree of the owning repository, opened as a draft pull request, and landed by that repository's captain after approval | Rule | `design-draft-pr` · `advisor`, `captain` · `design` |
| 26 | A major new feature starts with a design document without asking first; only the finished document goes for approval | Rule | `major-feature-design-first` · `all` · `design` |

## Authority and running the shift

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 27 | Where the grants file is and how it loads | Prose | A pointer; it names the house catalog after the change |
| 28 | Where repair mode came from, and its overwhelm thresholds | Prose | History; the thresholds are the skill's values |
| 29 | No sentry where a drain repairs its own pull requests; the sergeant watches and the captain unblocks | Rule | `no-sentry-with-auto-fix` · `chief`, `captain` · `staffing` |
| 30 | A captain pauses its sentry when no work is expected | Rule | `pause-idle-sentry` · `captain` · `staffing` |
| 31 | Issues and lessons are notes-store tags; seats read them before raising or starting | Skill | The records reference. The project name is setting 8 |
| 32 | Refresh without asking; the chief orders a refresh at a set share of context | Rule | `refresh-without-asking` · `chief` · `refresh` |
| 33 | The chief compacts and never clears; so does a captain the admiral has typed to | Rule | `compact-not-clear` · `chief`, `captain` · `refresh` |
| 34 | A reinforcement starts on a turn the admiral typed, or as a card he starts | Rule | `reinforcement-start` · `chief` · `staffing` · enforced by the host app |

## Directions that carry no grant

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 35 | Who answers the tracker's decision requests on the admiral's behalf, and what is raised to him | Rule | `answer-decision-requests` · `chief` · `decision-request` (class `operator`). Recorded in its current form: the operator replaced the sentence the house file still carries |
| 36 | A host auto-mode denial is reported once; nobody proposes a standing permission rule; no session edits permission settings | Rule | `auto-mode-denial` · `all` · `host-permission` · enforced by the host's auto mode |
| 37 | The admiral starts and restarts drains; a captain says once that one is needed, may wind one down at close and may deploy | Rule | `admiral-starts-drains` · `captain`, `chief` · `drain` (class `operator`) |
| 38 | Repilots go through the chief's tracker tool; the chief never re-runs a refused shell command | Rule | `repilot-through-chief` · `chief`, `captain` · `repilot` (class `override`) |
| 39 | A tracker refusal is information: record it and pass it up; never retry with the override when no grant covers the act | Rule | `refusal-is-information` · `all` · `override-use` (class `override`) |
| 40 | What a sergeant's override covers | Grant | The sergeant's `override` entry already says it in its limit |

## Start, close, files and folders

| # | Direction | Placement | Rule id, `to`, `about` · or the reason |
| --- | --- | --- | --- |
| 41 | One host connector is switched off before the first start | Rule | `connector-off-at-start` · `chief` · `start` |
| 42 | No session is switched on for notes capture, and nobody asks | Rule | `notes-capture-is-admirals` · `all` · `notes-capture` |
| 43 | Overnight residents are filed at close for workspaces with pending tasks and no seat | Rule | `overnight-residents` · `chief` · `close`. To be re-read against the tracker's standing seats when it migrates |
| 44 | The closing push check | Rule | `closing-push-check` · `chief` · `close` |
| 45 | The aide is the admiral's to close | Rule | `aide-close` · `chief` · `close` |
| 46 | Nothing is written in a host's home directory; scratch files go in one named folder and are deleted | Rule | `no-files-in-home` · `all` · `files` |
| 47 | Seat files go in the seat folder | Skill | The seat folder is the product's default |
| 48 | A session's worktrees go in one named folder; commit when it builds, push when it is a pull request | Rule | `worktree-location` · `all` · `files` |
| 49 | Each seat retitles its own chat | Skill | The start procedure and each role's first turn |
| 50 | Every session's forge account is the operator's, so one session's approval is not an independent review | Skill | The authority reference |

## What the lists come to

| Seat | Rules that bind it | At the 240-character limit |
| --- | --- | --- |
| Chief | 27: 19 that name the chief and 8 for `all` | About 5 KB |
| Captain | 14: 6 that name the captain and 8 for `all` | About 3 KB |
| Any other seat | 8 for `all`, and for the advisor 1 more | About 2 KB |

Subjects the rules above use: `records`, `staffing`, `host-config`, `design`, `escalation`, `wake`, `refresh`, `decision-request`, `host-permission`, `drain`, `repilot`, `override-use`, `start`, `notes-capture`, `close`, `files`. Sixteen subjects for 29 rules. The subjects with more than two rules are `staffing` (7), `close` (3) and `design` (3).

## Task References

No public issue or pull request is cited.
