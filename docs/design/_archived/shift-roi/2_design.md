---
title: Formation — Shift ROI telemetry and baseline — Design
owner: codex
created_date: 2026-12-10
updated_date: 2026-12-19
last_validated: 2026-12-10
status: Deprecated
feature: shift-roi
doc_role: design
type: design
summary: Authoritative sources, deduplication keys, interval-censored clearance rules, denominator exclusions, matched seven-day cohort comparison, a worked fixture replay and a bounded pilot plan for Formation shift ROI telemetry.
tags: [shift-roi, telemetry]
paths: ["crates/formation-core/src/app/**", "crates/formation/src/command/**", "plugin/skills/formation/references/close-out.md"]
related_features: [0-formation, roster, delegated-authority, mail-log, watch]
related_artifacts: []
---

# Formation — Shift ROI telemetry and baseline — Design

This document specifies how Formation measures a staffed shift at close-out and compares it against the solo-plus-residents baseline defined in the [Formation overview](../../0-formation/1_overview.md#how-we-know-it-works). It covers the collection boundary across Formation, Orbit and Scribe, the exact metric contract, cohort matching across seven-day windows, a deterministic fixture walkthrough, and the pilot plan that precedes any CLI or skill change.

## Contents

- [1. Ownership and collection architecture](#1-ownership-and-collection-architecture)
- [2. Close-out metric contract](#2-close-out-metric-contract)
- [3. Matched seven-day baseline comparison](#3-matched-seven-day-baseline-comparison)
- [4. Fixture replay](#4-fixture-replay)
- [5. Bounded pilot plan](#5-bounded-pilot-plan)
- [6. Approved choices and limits](#6-approved-choices-and-limits)
- [Task References](#task-references)

## 1. Ownership and collection architecture

Formation and Orbit remain separate layers with separate protocols:

- **Formation owns staffed shift reporting.** Seats, units, divisions, room mail, watches, grants and requests belong to Formation. At close-out, Formation produces one room-wide aggregate report (with per-workspace and, in a divided shift, per-division breakdowns) anchored on the opening chief's close-out assignment and persisted in the room directory (`~/.formation/rooms/<room>/roi-report.json` once implemented; recorded as a structured block and evidence manifest on the chief's assignment during the read-only pilot).
- **Orbit remains the execution core.** Tasks, drains, deliveries, operational attention, human decision queues and operational residents belong to Orbit. Formation reads Orbit owner-workspace records through existing read-only surfaces (`orbit.task.list`, `orbit.task.show` with `field: "delivery"`, `orbit.decision`, `orbit.attention`, `orbit.resident.show`, `orbit.resident.digest`, and mandate `resident.checkpoint` history). No resident joins a Formation room, no Formation grant modifies Orbit resident rights, and no Orbit execution path changes to serve this report.
- **Scribe supplies optional attributed conversational evidence.** Where available, check open items (`scribe entry list --tag open-item --json`), group membership (`scribe group show <room>`) and opted-in session records. A group join alone proves neither transcript coverage nor operator exposure.

### Collection roles at close-out

1. **Workspace captain (`<ws>-0-capt`).** Compiles the workspace evidence slice for its owner-qualified workspace selector (`hm_<owner>/ws_<name>`) over the shift's UTC window `[window_start, window_end)`: verified deliveries, workspace Orbit decisions/acts, attention watch observations and source clearances, unit session IDs and usage coverage.
2. **Division chief (when divided) / Opening chief (`0-chief`).** Reconciles captain slices with room-wide Formation records (`formation request list --json`, `formation mail log --json`, `formation roster show --json`, `formation grant list --json`, `formation watch list --json`), deduplicates cross-channel asks, computes cross-division request counts (`binds` spanning two or more divisions), and records the room report and evidence manifest.
3. **Solo session and baseline audit owner.** The solo session records direct asks. The audit owner reconciles those records with resident requests, operator-facing channels and the same owner queries used by captains. The audit adds no live coordination role.
4. **Independent retrospective reviewer.** After each window a reviewer outside the decisions and escalation paths applies the same rubric to both cohorts. Record the reviewer, evidence references and classifications. Hand any case involving the reviewer to another independent reader or mark it unknown.

Every slice carries an **evidence manifest** before any number is interpreted:

```json
{
  "schema": "formation.shift-roi.v1",
  "cohort": "formation_staffed",
  "room": "g-example",
  "window_utc": {"start": "2026-12-11T02:29:00Z", "end": "2026-12-11T10:29:00Z"},
  "workspaces": [
    {
      "selector": "hm_owner01/ws_formation",
      "base_branch": "agent-main",
      "coverage": {
        "formation_requests": "complete",
        "orbit_decisions": "complete",
        "direct_chat_asks": "complete",
        "orbit_delivery": "complete",
        "attention_stream": "partial_degraded_intervals",
        "session_usage": "partial"
      }
    }
  ]
}
```

## 2. Close-out metric contract

Every metric is defined over an explicit half-open UTC interval $[T_0, T_1)$ and a fixed set of owner-qualified workspaces $W$.

### 2.1 Overview of metrics

| Metric | Key | Authoritative sources | Numerator / unit | Dedup key | When data is missing or zero |
| --- | --- | --- | --- | --- | --- |
| Unique operator exposure | `operator_asks` | Operator-facing presentation, direct-ask receipt or attributable answer linked to a decision episode | Distinct decision episodes reaching the operator in $[T_0, T_1)$ | `exposure_key` across carries, same-fact reopens and cross-channel links | Measured `0` valid only when all active ask channels for $W$ are `complete`; otherwise `insufficient_evidence` |
| Lower-tier settleable share | `settleable_lower` | Exposed episodes + contemporaneous `grant list` / house rules (or resident `rights`) | `{yes, no, unknown}` counts over `operator_asks` | Inherits `exposure_key` | Missing grant snapshot or ambiguous scope marks that episode `unknown`, never `no` |
| Headline ROI ratio | `asks_per_shipped_task` | `operator_asks` and `verified_shipped_tasks` | `operator_asks / verified_shipped_tasks`, always paired with `(num, den)` | Inherits numerator and denominator dedup | `0.00` when `num = 0, den > 0` and coverage complete; `undefined (zero_denominator)` when `den = 0`; `insufficient_evidence` if either input is incomplete |
| Settlements by tier | `settlements_by_tier` | Formation requests, seat decision logs, Orbit decisions, resident checkpoints | Count settled in $[T_0, T_1)$ by final settling tier + `unresolved` | One credit per episode to final settling tier; passes tracked in `hop_count` | Unsettled asks stay `unresolved`; missing tier provenance marks `unknown_tier` |
| Attention opens, clears and median clearance | `attention_clearance` | Watch probe logs / `orbit.attention` snapshots + Orbit task/run/PR/CI event timestamps | Episodes opened, episodes cleared, exact median seconds and a separate labeled estimate | `episode_key = (workspace, kind, subject_id)` across fingerprint edits | Only paired source timestamps enter the exact median. Show bounds, coverage and censored counts |
| Verified shipped tasks | `verified_shipped_tasks` | Owner `orbit.task.show` (`field: "delivery"`) + integration-branch git/forge merge records | Unique `(owner_workspace, task_id)` landing a verified diff in $[T_0, T_1)$ | Owner task ID (follower runs credit owner once at landing) | `0` is a valid count when all owner and forge records reconcile; `no_diff_completions` and `carryover` reported separately |
| Staffed sessions, residents and usage | `staffing_and_usage` | `formation roster show`, `mail who`, Scribe group joins, host/Scribe usage, Orbit `resident.metrics` & checkpoints | Logical seats, distinct backing sessions including replacements, reinforcements, token/turn totals + `M/N` coverage | Seat name for logical seats; provider session ID for backing sessions; mandate ID for residents | Missing session usage is `missing` (with `M/N` coverage ratio), never `0`; partial totals are flagged `partial` |
| Wakes with no action | `empty_wakes` | Watch/mail delivery receipts + seat turn records; Orbit `resident.checkpoint` rows | Recorded model wakes ending with zero actions, answers or escalations; resident `idle` and renewal-only `waiting` cycles count, `unchanged` skips do not | `(seat_or_mandate, wake_id_or_cycle_id)` | Background shell polls with no model turn count `0` wakes; wakes lacking outcome records are `not_measured` |

### 2.2 Unique operator exposure and cross-channel deduplication

A choice enters `operator_asks` once, in the window containing its first verified presentation to the operator. Use the same test for Formation requests, Orbit decisions and acts, resident escalations, Scribe items and direct chat.

1. **Identify the choice.** Assign `exposure_key` from the originating scope, channel and decision ID plus episode number. For a direct ask use the session and a unique ask ID. Keep a crosswalk from every relay to that exact key, including a decision ID within a task. A shared task ID or similar wording cannot merge two decisions. Count a cross-workspace choice once in the aggregate and attribute it to its originating workspace.
2. **Prove exposure.** Retain the UTC time and reference for a delivery or rendering of the specific ask on an operator-facing surface, a direct-ask receipt, or a verified operator answer to that episode. An answer alone proves exposure by answer time. Use it only when the first exposure can be placed in the window. If a boundary is ambiguous, mark timing unknown. A holder change, human queue entry, mail to a chief, notification attempt or Scribe capture proves routing only. Record `queued_unpresented` when complete records show no presentation and `unknown` when records are incomplete. Neither enters the observed count. Unknown exposure or unresolved linkage makes the headline insufficient.
3. **Log every direct ask.** Each operator-facing session in either window, including advisors, replacements and the solo session, writes one line per choice when presented, even for a relay. Use its assignment or the pilot record. A resident presenting directly follows the same rule through its recorded presentation evidence and the audit owner's receipt. For example:

   `operator-ask | at=06:15Z | session=chief-1 | episode=alpha/chat-02/1 | presented=turn-41`

   Record the full UTC date in the receipt or its enclosing slice. Inventory all active sessions and channels, reconcile each session's receipts with its close-out declaration (including explicit zero) and cross-check available delivery or opted-in turn logs. Missing declarations or unexplained gaps preclude complete coverage.
4. **Carry the episode history.** A carry, reminder or same-fact reopen preserves its key and first presentation. A previously queued choice can first reach the operator this week. A previously exposed choice contributes only to carryover. A materially different choice after settlement gets a new episode and needs fresh proof.

For `settleable_lower`, the independent reviewer checks authority, scope, availability and evidence at first exposure. Record `yes` when a live lower tier, solo coordinator or resident could settle under its actual grant or mandate with the facts then available. Record `no` for a proven operator reservation, hold or absence of eligible authority. Missing contemporaneous rights, timing or scope yields `unknown`. Report all three counts against exposed episodes. Keep the actual answer and final resolver separate from this judgment.

### 2.3 Escalation settlements by tier

Exposure measures what reached the operator; settlement measures **where decisions actually terminated** during $[T_0, T_1)$:

- **Staffed Formation cohort:** `sergeant` (unit resolver actions and cleared holds within `repair`), `captain` (workspace approvals, landings and triage within `ship`/`land`/`repair`), `chief` (cross-unit and `direction`/`operator` settlements within chief grants), `admiral`, and `unresolved` (still waiting at $T_1$).
- **Solo-plus-residents cohort:** `resident` (autonomous decisions recorded in `resident.checkpoint.decisions` or `answer_triage` settlements), `solo_session` (interactive operator-paired session settlements that did not require a separate queued decision wait), `admiral` (verified operator answers on any channel or manual overrides), and `unresolved`.

An escalation passed upward (`sergeant -> captain -> chief -> admiral`) increments `settlements_by_tier[admiral]` by `1` and records `hop_count = 3`. Intermediate pass-ups are never counted as settlements.

### 2.4 Attention opens, clearances and censored durations

Track one continuous episode per owner selector, kind and stable subject (task, run, friction, host or branch). Keep an occurrence number for recurrences after confirmed closure. Fingerprint, severity or wording changes only increment `mutations`. Record coverage by owner, kind, filters, permissions and time span.

- **Opening.** Prefer the source timestamp for the transition into the condition. Otherwise bracket the opening between the last complete absence and first presence. A first presence without an earlier bound is left-censored. Report unknown age and the first observation time. Count a new opening only when the event or its entire bracket belongs to the window.
- **Resolution.** Prefer a matching source event that ends the condition, such as a clean repilot or green run on the affected branch head. Otherwise require two consecutive successful, complete, untruncated snapshots that omit the subject with the same owner, kinds, filters and visibility as the last presence. Verify all pages and source health. A delta can omit unchanged items. A delta, gap, degraded or partial read, changed scope or reappearance breaks the omission streak. A change of visibility alone cannot prove resolution. This follows the [watch rule](../../watch/2_design.md) for two clean reads, applied to the underlying subject.
- **Bounds.** After confirmation, clearance lies in `(last presence, first clean absence]`. The second omission confirms the first and supplies no event time. A gap before the pair widens the bracket. Mark widths over 300 seconds as `interval_censored`. Keep an unresolved episode right-censored at close. Report intervals crossing a window boundary as unattributed unless a source event locates them. Count confirmed opens and clears independently, including clears of carry-ins, and disclose missed coverage.
- **Durations.** For known bounds, subtract latest possible opening from earliest possible clearance (floor at zero), and earliest opening from latest clearance, to get lower and upper duration bounds. Report `median_exact_seconds` and its sample size using only pairs of source timestamps. Separately, `median_estimate_seconds` uses those exact durations plus midpoints of bounded durations at most 300 seconds wide, with sample size and maximum half-width. Label it an estimate whenever any midpoint enters. Report wider intervals, left- and right-censored episodes separately. An empty sample is `not_measured`. Use the mean of the middle two values for even samples.

### 2.5 Verified shipped tasks (the denominator)

A task enters `verified_shipped_tasks` for window $[T_0, T_1)$ if and only if:

1. It belongs to an owner-qualified workspace in $W$ (follower shadow records never count independently).
2. A verified non-empty change landed on that workspace's integration branch in the window. Join the owner task and its delivery history to the landed commit and landing timestamp. For a manual merge, require an explicit owner task-to-PR link and verify the forge merge time, target branch, commit and diff. A PR count, commit author date or task status alone cannot establish shipment.
3. Credit each owner task once at its first qualifying landing across the two windows. Collapse retries, follower copies and multiple PRs for that task. A shared PR needs evidence of each credited task's delivered scope. Reconcile the owner and forge lists, recording unrelated changes and unresolved links. An unresolved candidate makes delivery coverage incomplete.

Three companion counts are always reported beside `verified_shipped_tasks` and **never added to it**:

- `no_diff_completions`: tasks moved to `done` or close-out `review` in $[T_0, T_1)$ with no landed repository diff (shift assignments, advisor records, audits, duplicate rejections and `no-diff-expected` verifications).
- `carryover_landed`: subset of `verified_shipped_tasks` whose `started_at < T_0` and `t_land >= T_0`. Assigning credit at `t_land` prevents double counting across adjacent windows while disclosing pipeline momentum inherited from the prior window.
- `carryover_in_flight`: tasks started in $[T_0, T_1)$ that remain `in-progress` or `review` (unmerged) at $T_1$.

### 2.6 Staffed sessions, resident cycles, usage and empty wakes

Coordination cost is tracked separately from drain worker execution cost and kept side by side across the two architectures:

- **Formation seats and replacements.** Reconcile `formation roster show --json` with actual room joins (`formation mail who --json` / room join audit) and `scribe group show <room>`:
  - `logical_seats_staffed`: distinct roster seats that joined during the shift.
  - `backing_sessions`: distinct host conversation/thread IDs bound to those seats. A mid-shift takeover by a new session increments `replacements` and `backing_sessions`, leaving `logical_seats_staffed` unchanged.
  - `reinforcements_added`: seats added after initial shift startup.
  - `session_usage`: sum of `input_tokens`, `output_tokens`, `cache_read_tokens` and `turns` across backing sessions that expose verified usage, paired with **`usage_coverage = measured_sessions / backing_sessions`**. Any session without host or Scribe transcript metrics (for example, a session registered in Scribe group `g-nn` whose provider transcript was not cataloged or refused backfill) is listed under `missing_usage_sessions` and marks the total `partial`.
- **Orbit residents (side-by-side Orbit path).** Read owner `orbit.resident.metrics` and mandate `resident.checkpoint` comments for `mandates_active` and resident usage, and owner run records for occupancy as specified below. At the [Orbit source revision used for this design](https://github.com/constellation-works/orbit/blob/6fabe24cdfc92f4c036966d3d85ed22c6c13d9c3/crates/orbit-core/src/app/resident/metric/measure.rs#L278-L307), `usage.cycles` contains a row for every in-range checkpoint, including `unchanged` and `incomplete`, keyed by `cycle` and `run_id` and carrying `outcome`. Token fields and `cost_usd` are null when there is no invocation; tokens are also null if any invocation lacks usage, and cost is null if pricing is incomplete. `usage.total.cycles` counts all rows, and each aggregate counter is null if any constituent row lacks it. `usage.progress` and `usage.idle` are outcome subsets, not a model-only total; there is no top-level waiting counter. Do not use `usage.total` as model usage.
  - *Reconciliation.* Join rows to checkpoint comments by mandate, `run_id` and `cycle`, verify outcome and checkpoint time, and apply the shift's half-open $[T_0, T_1)$ window to the comments. Reconcile missing, duplicate or conflicting rows and comments before claiming complete coverage; an unavailable source makes the affected counts and usage partial or `not_measured`. Retain the source references and invocation evidence. A completed model outcome or evidence of a `cycle`/`cycle_fallback` invocation establishes a model cycle; a null usage field alone cannot establish whether one started. Sum each token counter only over confirmed model cycles; if any such row lacks that counter, report the observed subtotal as partial with measured/confirmed coverage, not a complete total or zero. Apply the same rule separately to cost. Derive waiting from reconciled outcomes.
  - *Model-invoking cycles.* `cycles_total` counts confirmed model cycles and splits across `progress`, `idle`, `waiting`, `handoff`, `ended` and confirmed model-invoking `incomplete` outcomes. The split sums to the confirmed count. A synthesized `incomplete` checkpoint alone does not prove invocation: without invocation evidence report it separately as an unknown model-start count, make the model count and usage coverage partial, and do not assign it zero usage. It is not healthy scheduled coverage regardless of invocation evidence.
  - *Occupancy.* On the owner host read `orbit run show <run_id> --json` for each reconciled checkpoint, using the owner workspace and the metrics row's `run_id` as the join to the run; retain the mandate, cycle, run ID and source references. From the complete displayed step trail select each actually started `cycle` or `cycle_fallback` step of the resident cycle pipeline. The [run projection](https://github.com/constellation-works/orbit/blob/6fabe24cdfc92f4c036966d3d85ed22c6c13d9c3/crates/orbit-core/src/app/run/record/projection.rs#L581-L614) exposes step `target_id`, `started_at`, `finished_at` and `duration_ms`. Occupancy is the sum of the elapsed step intervals `[started_at, finished_at)` in seconds, counting each distinct recorded attempt once, including failed attempts. This is resident activity wall time, including overhead or waiting inside the step, not pure model compute time; exclude `observe`, `finalize` and gaps between steps or cycles. Require nonnegative, ordered endpoints and a consistent duration; ambiguous, duplicated or incomplete attempt trails cannot establish a total. Do not infer timing from checkpoint publication or recovery slot-minutes.
    Attribute the whole occupancy of a cycle to the window containing its checkpoint time, just as for cycle counts; do not clip step intervals at window boundaries. Thus adjacent windows cannot double-count a checkpoint, even when its step crosses a boundary. A reconciled `unchanged` skip with evidence that no model step started contributes zero. If a cycle has an unknown model start, an unavailable run or required step timing, or an incomplete or ambiguous trail, report timing `missing` for that cycle; report an observed subtotal only as `partial` with measured/required cycle coverage and list missing IDs. Never substitute zero. A complete total requires complete checkpoint and run coverage, including evidence of all attempts.
  - *Skip checkpoints.* `unchanged_skips` counts Core-written `resident.checkpoint` records with `outcome == "unchanged"`, written when the skip guard suppresses a redundant turn. No model cycle starts, so each is `0` model wakes and contributes no model tokens. Report them beside, never inside, `cycles_total`. Their metrics rows normally have null telemetry; exclude those rows before summing model usage. Reconcile them with checkpoint comments and mark the count `not_measured` when those comments are unavailable.
- **Wakes with no action (`empty_wakes`).**
  - *Formation seat:* a recorded model wake (triggered by a watch alert envelope, seat mail delivery, or scheduled timer turn) whose completed turn produced zero repository/tracker mutations, zero advisory/request answers, and zero new escalations. A background shell command waiting on `formation mail inbox --wait` or a watch probe script that exits clean without invoking a model turn consumes **zero model wakes** (`0`). Require a distinct wake ID, model invocation and completed outcome for each count, including solo turns. A missing invocation or outcome log yields `not_measured` for that coverage gap.
  - *Orbit resident:* a completed model-invoking cycle counts as an empty wake in either of two cases. (a) `outcome == "idle"`: the resident woke with no open request and recorded zero mutations, answers and new escalations. (b) `outcome == "waiting"`: requests remain open, and the cycle's actions only renew existing heartbeat status or unchanged standing warnings under the same wake digest. A `waiting` cycle with any other action, and every `progress`, `handoff` or `ended` cycle, is not empty. A Core-written `unchanged` skip checkpoint is `0` model wakes and is never an empty wake. A synthesized `incomplete` checkpoint has no completed outcome and yields `not_measured` for that cycle.

## 3. Matched seven-day baseline comparison

The [Formation overview](../../0-formation/1_overview.md#how-we-know-it-works) sets a one-week rule: a formation that does not lower the questions reaching the operator per task shipped after a week of use is changed or dropped. This design preserves the **seven-day (`168h` UTC) window** per cohort because single-day shifts suffer severe carryover variance and weekday/weekend skew, while adding explicit matching guards so an invalid week is flagged rather than misread.

### 3.1 Cohort definitions and matching criteria

Use the same owner selectors for Orbit, Formation, Scribe and Canon. Record the integration branches, start instant and intended staffing schedule before opening the first window. Staff Formation for the first 168 hours (F), then use one solo session plus residents for the following 168 hours (B). Record daytime and overnight coverage separately, including any overnight residents in F. Reconcile across shifts before dividing the weekly totals.

The following are proposed pilot tolerances. Freeze them before collection. For relative differences use the absolute difference divided by the larger value, with two zeros matching. Compare each workspace separately for workload and resident policy. Report pooled counts as well.

| Dimension | Eligibility for a comparison |
| --- | --- |
| Schedule | Same weekday and hour coverage, with operator active hours within 25% using the same session clock in both weeks. |
| Workload | Ready backlog at entry and new intake during the window each within 25%. Count unique owner tasks and exclude coordination records from both. |
| Mix | Among the union of starting backlog and intake, hard or xhard shares within 15 percentage points and high-stakes shares within 10 points. Freeze tags and tier at entry. High stakes means design, breaking-change, security or release. Show unknowns. If unknowns could breach a tolerance, the match is unverified. Two empty pools match. A single empty pool fails the workload test. |
| Resident coverage | Predeclare hours, rights and cadence per workspace and time band, including planned absence. Match rights and cadence in shared resident hours. Require at least 90% of scheduled cycles evidenced in each active band and coverage within 10 percentage points across shared bands. A scheduled heartbeat or sweep is evidenced by an accepted `resident.checkpoint` record: a completed model cycle (`progress`, `idle`, `waiting`, `handoff` or `ended`) or a Core-written `outcome == "unchanged"` skip checkpoint. A synthesized `incomplete` crash checkpoint is not healthy coverage and leaves its scheduled cycle unevidenced. Reconcile skip rows with checkpoint comments as in §2.6. Record B-only hours replacing staffed time as part of the treatment. Flag any unplanned authority or cadence change, missing schedule or unexplained coverage difference as a failed match. |
| Drain and sweep policy | Match auto-fix, approval policy, concurrency and sweep schedules throughout. Record changes and reject unequal settings. |
| Incidents | Record owner downtime, provider outages and red-base freezes. An asymmetric incident over 12 consecutive hours fails the match. |

### 3.2 Comparison outputs and decision outcomes

Show raw asks, verified shipments, carryover, coverage and the ratio for each cohort. Report secondary measures separately. Use the first applicable row, comparing unrounded ratios by cross multiplication.

| Condition | Verdict |
| --- | --- |
| Incomplete exposure or delivery evidence in either window | `insufficient_evidence` |
| Either verified shipment count is zero with complete records | `undefined_zero_shipped` |
| Either cohort ships fewer than 15 tasks, or a match fails or cannot be verified | `insufficient_evidence` |
| F has fewer asks per verified shipment than B | `favors_formation` |
| F ties or exceeds B | `favors_baseline` under the one-week improvement rule |

A complete zero numerator with positive shipments is a measured zero. Keep a lineup that meets the improvement rule and inspect its overhead. Otherwise change or drop it only on a valid comparison. The ordered windows support an operational decision, with carryover and time trends as potential confounders.

## 4. Fixture replay

### 4.1 Two synthetic close-outs

Use `fixture-shift-roi-v2` below for a worksheet replay. Both slices run from 02:30 to 10:30 UTC on separate days in the same example owner workspace `hm_owner01/ws_alpha`. Times inherit their slice date. Each slice has a complete channel inventory, all direct-ask declarations and reconciled owner and forge lists. The example is deliberately too small for a weekly verdict.

| Episode | F evidence | B evidence |
| --- | --- | --- |
| `req-04` | Prior room presentation yesterday, carried open and still unanswered | Same prior presentation on a carried solo decision, still open |
| `dr-alpha-09` | Raised 03:10, relayed only to the chief in mail 12, still queued. Complete operator delivery log has no presentation | Resident raised the act at 03:10. Operator delivery record 12 names this act at 03:12. Still unanswered. The mandate reserves the act for the operator |
| `req-19` | Sergeant passed a shipping choice to the captain at 04:00. Captain settlement recorded at 04:06 | Resident settled the shipping choice at 04:06 under its mandate |
| `req-19#reopen-1` | A new breaking change at 05:20 required operator approval. Captain passed it through the chief. Presentation 31 at 05:26 and operator answer 32 at 05:40 both reference this reopen | The same new choice reached the operator through the solo session. Direct receipt 31 at 05:26 and operator answer 32 at 05:40 reference this reopen, which the mandate reserves for the operator |
| `chat-02` | Chief direct receipt 41 at 06:15 for a routine promotion and operator answer 42 at 06:17. The available captain's recorded grant covered it | Solo direct receipt 41 at 06:15 and operator answer 42 at 06:17. A live resident held the applicable promotion right |

In both slices, 31 and 41 identify the presenting session, time, episode and operator-facing turn. In F, 12 is an internal relay. In B, the audit owner links receipt 12 to the resident delivery. Only B exposes the resident act. Each answer identifies the operator and the choice. An independent reviewer confirms the authority facts at each exposure.

**Landing ledger.** Each slice supplies ten distinct owner delivery rows, `task-101` through `task-110` in F and `task-201` through `task-210` in B. Each points to its own verified non-empty integration commit at 05:00 within its slice. The first two started before entry. A follower reports the first landing in each slice again. A manual hotfix links owner task `task-111` in F or `task-211` in B to its own distinct PR, verified merged to the same branch with a non-empty diff at 05:50. Three other records in each slice closed with no diff. No work remains in flight.

**Attention ledger.** Replay the same observations in each slice. All snapshots below are complete and use identical filters unless marked otherwise.

| UTC | Observation |
| --- | --- |
| 02:35:00 | Source records opening of a pilot warning. Snapshot sees it. |
| 03:15:00 | Same subject changes severity and fingerprint. |
| 03:17:00 | Degraded empty response. |
| 03:19:00 | Same warning present. |
| 03:41:10 | Owner history records clean repilot ending the warning. |
| 04:10:00 | Source records red CI opening. Last observed present at this time. |
| 04:12–04:52 | Reader paused for 2,400 seconds. No source resolution timestamp. |
| 04:52:00 | First clean omission of red CI. |
| 04:54:00 | Second clean omission confirms clearance in (04:10, 04:52]. |

**Session and wake ledger.** F has four joined roster seats (chief, advisor, captain and sergeant). The advisor changed from session a1 to a2. The four sessions other than the captain total 1,420,000 input, 210,000 output and 9,800,000 cache-read tokens. The captain has neither usage nor wake logs. The other four logs are complete. Three shell waits expired without invoking a model. Independently, a2's timer records w1, w2 and w3 each link to a distinct completed model turn at 07:00, 07:15 and 07:30. Each outcome records zero mutations, answers and escalations. All other measured wakes took action. B has one solo session with complete wake records and one resident mandate with four scheduled cycles in one band, each with an accepted checkpoint. Three are completed model cycles: one `progress`, one `idle` (a sweep wake with no open request and zero mutations, answers and escalations) and one `waiting` that renewed only the same heartbeat with an unchanged digest. The fourth is a Core-written `unchanged` skip checkpoint with no model turn. The solo session had no empty turns. B supplies no usage counters.

| Output | F | B |
| --- | --- | --- |
| New operator exposures | 2 (reopen and chat) | 3 (act, reopen and chat) |
| Carried open / queued unpresented / unknown | 1 / 1 / 0 | 1 / 0 / 0 |
| Lower tier yes / no / unknown | 1 / 1 / 0 | 1 / 2 / 0 |
| Settlements and unresolved | 1 captain, 2 operator, 2 unresolved | 1 resident, 2 operator, 2 unresolved |
| Verified shipped / carryover landed / no diff | 11 / 2 / 3 | 11 / 2 / 3 |
| Asks per shipped task | 2 / 11 ≈ 0.182 | 3 / 11 ≈ 0.273 |
| Attention opened / cleared / mutations | 2 / 2 / 1 | 2 / 2 / 1 |
| Exact median | 3,970 s (n=1) | 3,970 s (n=1) |
| Wide intervals excluded | 1, CI duration (0, 2,520] s | 1, CI duration (0, 2,520] s |
| Staffing and usage | 4 seats, 5 sessions, 1 replacement, 0 reinforcements, usage 4/5 partial | 1 solo session, 1 mandate, 3 model cycles (1 progress, 1 idle, 1 waiting) plus 1 unchanged skip, usage missing |
| Resident coverage | Not applicable | 4 of 4 scheduled cycles evidenced (100%), no `incomplete` |
| Empty model wakes | 3 observed, 4/5 sessions covered | 0 solo, 2 resident (1 idle, 1 waiting), complete; skip checkpoint adds 0 |

Both medians use the warning's source timestamps. The separate estimate has the same single observation. The first clean CI omission is 42 minutes after last presence. Its wide interval contributes one clearance and no duration sample. The slices yield `insufficient_evidence` for comparison because neither lasts a week or reaches 15 shipments. As negative controls, remove the second omission to leave CI unresolved, remove a direct-ask declaration to make exposure coverage incomplete, or replace B's skip checkpoint with a synthesized `incomplete` checkpoint to drop resident coverage to 3 of 4 (75%) and fail the 90% gate.

**Usage reconciliation replay.** In a separate two-slot band, the checkpoint ledger and metrics rows join on mandate, run and cycle:

| Slot | Checkpoint and invocation evidence | Metrics row: input / output / cache-read tokens | Treatment |
| --- | --- | --- | --- |
| 1 | `progress`, model invocation measured | 100 / 20 / 50 | One model cycle; include its counters and one evidenced scheduled slot. |
| 2 | Core `unchanged`, zero invocations | null / null / null | One skip; no model cycle or tokens, but one evidenced scheduled slot. |

The raw metrics report has `usage.total.cycles = 2` and null aggregate token counters. Filtering the reconciled skip yields `cycles_total = 1`, `progress_cycles = 1`, model usage 100 / 20 / 50 with 1/1 measured coverage, and scheduled coverage 2/2. If slot 2 instead has a synthesized `incomplete` checkpoint with no invocation evidence and null telemetry, report one confirmed model cycle and one unknown model start; the observed 100 / 20 / 50 is partial model usage, not a complete total. Scheduled coverage is 1/2. For empty wakes, slot 1 is measured non-empty (`progress`), while slot 2 is `not_measured` because its synthesized `incomplete` checkpoint has no completed outcome; empty-wake coverage is therefore 1/2.

**Occupancy replay.** In the B window `[02:30, 10:30)` on one UTC date, reconciled checkpoints for mandate `m1` join metrics rows `(m1, r1, 1)` and `(m1, r2, 2)` to these complete owner run step trails. All times below use that date.

| Run / checkpoint time | Step | Start | Finish | `duration_ms` |
| --- | --- | --- | --- | --- |
| `r1` / 02:31 | `cycle` | 02:29:00 | 02:31:00 | 120000 |
| `r2` / 04:08 | `cycle_fallback` | 04:03:00 | 04:08:00 | 300000 |

Both checkpoints fall in the window, so the complete occupancy is `(120000 + 300000) / 1000 = 420` seconds with 2/2 cycle timing coverage. The first step is counted whole across the start boundary; the gap between cycles is excluded. If the fallback timing record is unavailable, `r2` is timing `missing`: report `r1`'s 120 seconds as a partial subtotal, coverage 1/2, and no complete occupancy total.

### 4.2 Historical resident walkthrough

A prior 18 h 27 min tour supplies 19 checkpointed cycles (9 progress, 10 waiting). An earlier account quoted 54 min 18 s of occupancy, but the timing records needed to reproduce it are not supplied, so occupancy is `missing`, not a measured total. The ten waiting outcomes show only repeated status and warning renewals with an unchanged wake digest. The 19 recorded cycles used 2,302,606 input, 479,909 output and 25,215,821 cache-read tokens. Two resident-authored unblockers landed and the resident accepted one shortfall.

The audit also lists 63 merged repository PRs and three raised escalations, two marked answered. It lacks the complete owner-task-to-landing join and proof of operator presentation or attributable answers for each episode. Leave `verified_shipped_tasks`, `operator_asks`, lower-tier share and the ratio unverified. Preserve the observed counts without attributing the merges to a drain or resident. This walkthrough checks evidence availability only.

## 5. Bounded pilot plan

1. **Replay before collection.** Within one day, two independent readers each replay the synthetic fixture (§4.1) and read the same owner records for one completed staffed shift and one completed resident tour (§4.2). Compare episode keys, counts, time bounds, coverage gaps and verdicts. Record agreement on all three inputs before field collection. Resolve discrepancies or stop at `insufficient_evidence`. The Formation captain verifies review and landing before collection.

   The historical examples overlap. Use them to check what each source proves. The closed `g-15` room records eight request settlements, including two decisions on one task. The 19-checkpoint resident tour has two verified operator answers and two linked owner deliveries. Neither example establishes complete exposure or shipment totals. Keep both ratios unverified, record `insufficient_evidence` for the comparison and exclude these examples from the matched weeks.

2. **Compare two weeks.** After the replay and landing gates, record the schedule, selectors, planned resident coverage and frozen matching rules on the pilot record. Start at the declared UTC instant and stop after 336 hours. Collect receipts at presentation. Captains close their slices each shift. The baseline audit owner reconciles daily using the same queries. The opening chief and baseline audit owner retain the respective manifests, source references, episode tables and missing-data flags as pilot record artifacts through retrospective review. Keep room-local copies only where a room exists. Use the coordination record for the comparison and retain its evidence under the same policy as the assignment.
3. **Assess.** An independent reader adjudicates both weeks retrospectively. Stop comparative scoring on an irrecoverable coverage gap or failed match. Preserve diagnostic counts and use §3.2 for the verdict. Further automation of close-out and any CLI or skill changes require a separate implementation decision after the pilot.

## 6. Approved choices and limits

On 2026-12-10 the operator approved these pilot choices for PR #537.

- Use Orbit, Formation, Scribe and Canon for seven staffed days followed by seven matched days with one solo session and residents.
- Use independent retrospective adjudication in both cohorts.
- Require a one-line receipt from every operator-facing session for every direct ask in both cohorts.

The choices set the protocol. The captain's review and landing and the independent replay still gate field collection. Receipts depend on complete session declarations, and opt-in transcripts can only corroborate coverage. Usage totals remain secondary when providers expose different counters. Show inherited work and in-flight tasks beside both ratios so adjacent weeks' carryover is visible.

## Task References

PR #537 defines the shift measures, fixture and matched comparison.
