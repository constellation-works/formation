---
title: Formation — Shift ROI telemetry and baseline — Design
owner: gemini
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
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

This document specifies how Formation measures a staffed shift at close-out and compares it against the solo-plus-residents baseline defined in the [Formation overview](../0-formation/1_overview.md#how-we-know-it-works). It covers the collection boundary across Formation, Orbit and Scribe, the exact metric contract, cohort matching across seven-day windows, a deterministic fixture walkthrough, and the pilot plan that precedes any CLI or skill change.

## Contents

- [1. Ownership and collection architecture](#1-ownership-and-collection-architecture)
- [2. Close-out metric contract](#2-close-out-metric-contract)
- [3. Matched seven-day baseline comparison](#3-matched-seven-day-baseline-comparison)
- [4. Fixture replay](#4-fixture-replay)
- [5. Bounded pilot plan](#5-bounded-pilot-plan)
- [6. Concerns & Honest Limitations](#6-concerns--honest-limitations)
- [Task References](#task-references)

## 1. Ownership and collection architecture

Formation and Orbit remain separate layers with separate protocols:

- **Formation owns staffed shift reporting.** Seats, units, divisions, room mail, watches, grants and requests belong to Formation. At close-out, Formation produces one room-wide aggregate report (with per-workspace and, in a divided shift, per-division breakdowns) anchored on the opening chief's close-out assignment and persisted in the room directory (`~/.formation/rooms/<room>/roi-report.json` once implemented; recorded as a structured block and evidence manifest on the chief's assignment during the read-only pilot).
- **Orbit remains the execution core.** Tasks, drains, deliveries, operational attention, human decision queues and operational residents belong to Orbit. Formation reads Orbit owner-workspace records through existing read-only surfaces (`orbit.task.list`, `orbit.task.show` with `field: "delivery"`, `orbit.decision`, `orbit.attention`, `orbit.resident.show`, `orbit.resident.digest`, and mandate `resident.checkpoint` history). No resident joins a Formation room, no Formation grant modifies Orbit resident rights, and no Orbit execution path changes to serve this report.
- **Scribe supplies optional attributed conversational evidence.** Where a session was opted in by the operator or joined a Scribe group, Scribe provides open items (`scribe entry list --tag open-item --json`), group membership (`scribe group show <room>`) and session turn/pass records. Because capture is opt-in per session and local to the operator's workstation, Scribe never acts as an unverified denominator source.

### Collection roles at close-out

1. **Workspace captain (`<ws>-0-capt`).** Compiles the workspace evidence slice for its owner-qualified workspace selector (`hm_<owner>/ws_<name>`) over the shift's UTC window `[window_start, window_end)`: verified deliveries, workspace Orbit decisions/acts, attention watch observations and source clearances, unit session IDs and usage coverage.
2. **Division chief (when divided) / Opening chief (`0-chief`).** Reconciles captain slices with room-wide Formation records (`formation request list --json`, `formation mail log --json`, `formation roster show --json`, `formation grant list --json`, `formation watch list --json`), deduplicates cross-channel asks, computes cross-division request counts (`binds` spanning two or more divisions), and records the room report and evidence manifest.
3. **Independent counterfactual reviewer.** A seat outside the escalation path being graded (an advisor seat when staffed, or a separate post-shift audit pass) classifies whether each operator-exposed ask could have been settled by a lower tier under the grants or mandate rights active at the timestamp of exposure.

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
        "direct_chat_asks": "complete_via_receipts",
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
| Unique operator exposure | `operator_asks` | Formation `request list`, Orbit `decision` list/history, Scribe `open-item`, pilot `operator-ask` receipts | Distinct decision episodes reaching the operator in $[T_0, T_1)$ | `exposure_key` across carries, same-fact reopens and cross-channel links | Measured `0` valid only when all active ask channels for $W$ are `complete`; otherwise `insufficient_evidence` |
| Lower-tier settleable share | `settleable_lower` | Exposed episodes + contemporaneous `grant list` / house rules (or resident `rights`) | `{yes, no, unknown}` counts over `operator_asks` | Inherits `exposure_key` | Missing grant snapshot or ambiguous scope marks that episode `unknown`, never `no` |
| Headline ROI ratio | `asks_per_shipped_task` | `operator_asks` and `verified_shipped_tasks` | `operator_asks / verified_shipped_tasks`, always paired with `(num, den)` | Inherits numerator and denominator dedup | `0.00` when `num = 0, den > 0` and coverage complete; `undefined (zero_denominator)` when `den = 0`; `insufficient_evidence` if either input is incomplete |
| Settlements by tier | `settlements_by_tier` | Formation requests, seat decision logs, Orbit decisions, resident checkpoints | Count settled in $[T_0, T_1)$ by final settling tier + `unresolved` | One credit per episode to final settling tier; passes tracked in `hop_count` | Unsettled asks stay `unresolved`; missing tier provenance marks `unknown_tier` |
| Attention opens, clears and median clearance | `attention_clearance` | Watch probe logs / `orbit.attention` snapshots + Orbit task/run/PR/CI event timestamps | Episodes opened, episodes cleared, exact/bounded median clearance seconds | `episode_key = (workspace, kind, subject_id)` across fingerprint edits | Degraded reads never clear an item; intervals wider than 300s without source timestamps are `interval_censored` and excluded from an exact median |
| Verified shipped tasks | `verified_shipped_tasks` | Owner `orbit.task.show` (`field: "delivery"`) + integration-branch git/forge merge records | Unique `(owner_workspace, task_id)` landing a verified diff in $[T_0, T_1)$ | Owner task ID (follower runs credit owner once at landing) | `0` is a valid count when owner delivery history is readable; `no_diff_completions` and `carryover` reported separately |
| Staffed sessions, residents and usage | `staffing_and_usage` | `formation roster show`, `mail who`, Scribe group joins, host/Scribe usage, Orbit `resident.metrics` & checkpoints | Logical seats, backing sessions (replacements deduped), reinforcements, token/turn totals + `M/N` coverage | Seat name for logical seats; provider session ID for backing sessions; mandate ID for residents | Missing session usage is `missing` (with `M/N` coverage ratio), never `0`; partial totals are flagged `partial` |
| Wakes with no action | `empty_wakes` | Watch/mail delivery receipts + seat turn records; Orbit `resident.checkpoint` rows | Recorded model wakes ending with zero actions, answers or escalations | `(seat_or_mandate, wake_id_or_cycle_id)` | Background shell polls with no model turn count `0` wakes; wakes lacking outcome records are `not_measured` |

### 2.2 Unique operator exposure and cross-channel deduplication

An ask counts as **exposed to the operator** in $[T_0, T_1)$ when the first event that places it in front of the operator falls inside $[T_0, T_1)$:

1. **Formation request:** `waiting == "admiral"` timestamp, or direct settlement with `--admiral`.
2. **Orbit decision or act request:** `created_at` (or escalation transition to `to_operator`) on a human-queue `dr-*` record in $W$.
3. **Scribe open item:** `created` timestamp of an `open-item` entry whose `state` was `open` during the window.
4. **Direct chat ask:** an answer-seeking question or approval put directly to the operator in a chief, captain, advisor or solo chat without opening (1)–(3). During the pilot, every seat logs a one-line structured receipt (`operator-ask: <slug> | channel=chat | session=<id> | at=<utc> | record=<id>`) on its assignment whenever it asks the operator for a choice in chat; opted-in Scribe transcripts cross-check completeness.

**Canonical deduplication (`exposure_key`).** Multiple records merge into a single `exposure_key` whenever any of three links holds:

- **Explicit cross-channel link:** a Formation mail message, Formation request `--record`, or Scribe `open-item --related` names the same Orbit `dr-*` ID or human-escalation task ID (for example, a captain raising an Orbit act request and mailing the chief its `dr-*` pointer).
- **Room carry (`request carry`):** a request carried from a prior room retains its origin request lineage. If it already reached `waiting: admiral` in an earlier window, carrying it open into the current room records `carried_open = 1` and **`0` new operator exposures** in the current window.
- **Same-fact retry vs. material reopen:** re-sending or re-rendering an unanswered ask adds `0` exposures. If a settled ask is reopened because new facts invalidated the prior settlement (for example, a newly discovered breaking change or failed post-merge check), it mints a new episode suffix (`#reopen-1`) and counts as **`1` new exposure**.

**Counterfactual lower-tier classification (`settleable_lower`).** For each distinct exposed episode, the independent reviewer inspects the seat grants (`formation grant list`) or resident mandate `rights` active at exposure time:

- `yes`: a live subordinate seat or active resident held explicit class/right coverage, workspace scope and undo-cost authority to settle the ask without the operator, and escalated unnecessarily.
- `no`: the ask sat on the floor (`grant`, `credentials`), required an ungranted class (`release`, major `design`, `breaking`, `operator` drain start), or hit an explicit operator hold.
- `unknown`: contemporaneous grant state, task tags at exposure time, or direct-chat provenance is incomplete.

### 2.3 Escalation settlements by tier

Exposure measures what reached the operator; settlement measures **where decisions actually terminated** during $[T_0, T_1)$:

- **Staffed Formation cohort:** `sergeant` (unit resolver actions and cleared holds within `repair`), `captain` (workspace approvals, landings and triage within `ship`/`land`/`repair`), `chief` (cross-unit and `direction`/`operator` settlements within chief grants), `admiral`, and `unresolved` (still waiting at $T_1$).
- **Solo-plus-residents cohort:** `resident` (autonomous decisions recorded in `resident.checkpoint.decisions` or `answer_triage` settlements), `solo_session` (interactive operator-paired session settlements that did not require a separate queued decision wait), `admiral` (human answers on `dr-*` or manual overrides), and `unresolved`.

An escalation passed upward (`sergeant -> captain -> chief -> admiral`) increments `settlements_by_tier[admiral]` by `1` and records `hop_count = 3`. Intermediate pass-ups are never counted as settlements.

### 2.4 Attention opens, clearances and censored durations

Live `orbit.attention` delta reads show items that appeared or changed fingerprint since a cursor; they emit no explicit resolution record. Formation computes episode counts and clearance durations under five rules:

1. **Stable episode identity.** Each observed attention item maps to `episode_key = (owner_workspace_selector, item_kind, subject_id)`, where `subject_id` is the underlying task ID (`pilot_warning`, `pilot_hold`, `blocked`, `review_waiting`), run ID (`run_failed`, `run_stuck`), friction ID (`friction_untriaged`), host ID (`host_unhealthy`), or branch selector (`ci_red`).
2. **Mutation invariance.** If an open `episode_key` changes fingerprint because its severity, age text or summary mutated while remaining active, it stays the **same open episode** (`mutations += 1`), opening nothing and clearing nothing.
3. **Degraded-read guard.** Before interpreting any probe output, the reader checks `degraded`. If `degraded` is non-empty for that workspace or destination, the probe is marked `degraded_probe` and **cannot clear any open episode**.
4. **Clearance timestamp priority.**
   - *Exact source event (`exact`):* Where the underlying Orbit or forge record stores the exact resolution timestamp — task history leaving `blocked`/`proposed`, `dr-*` answered timestamp, PR `mergedAt`/`closedAt`, or GitHub Actions green workflow completion on the branch head — `t_clear` is that UTC timestamp.
   - *Bounded poll interval (`interval_bounded`):* Where only consecutive healthy, same-scope attention reads exist, with the item present at $t_{\text{last}}$ and absent at $t_{\text{next}}$, clearance occurred in $(t_{\text{last}}, t_{\text{next}}]$ of width $\Delta = t_{\text{next}} - t_{\text{last}}$.
5. **Median reporting rule.** Episodes with `exact` timestamps and `interval_bounded` episodes whose poll gap satisfies $\Delta \le 300\text{s}$ (midpoint $(t_{\text{last}} + t_{\text{next}})/2$, stating max bound error $\pm \Delta/2$) enter `median_clear_seconds`. Episodes with $\Delta > 300\text{s}$ (for example across a paused watch, a stopped reader notice, or an hourly resident cycle with no exact source timestamp) and episodes still open at $T_1$ are reported in `censored_episodes` and **excluded from any number presented as an exact median**.

### 2.5 Verified shipped tasks (the denominator)

A task enters `verified_shipped_tasks` for window $[T_0, T_1)$ if and only if:

1. It belongs to an owner-qualified workspace in $W$ (follower shadow records never count independently).
2. Its change landed a verified non-empty commit on that workspace's integration branch (`agent-main` or `main`) with commit/merge timestamp $t_{\text{land}} \in [T_0, T_1)$, confirmed either by `orbit.task.show` (`field: "delivery"`) or, for a manual merge, by the integration branch's git/forge merge commit referencing the task or pull request.

Three companion counts are always reported beside `verified_shipped_tasks` and **never added to it**:

- `no_diff_completions`: tasks moved to `done` or close-out `review` in $[T_0, T_1)$ with no landed repository diff (shift assignments, advisor records, audits, duplicate rejections and `no-diff-expected` verifications).
- `carryover_landed`: subset of `verified_shipped_tasks` whose `started_at < T_0` and `t_land >= T_0`. Assigning credit at `t_land` prevents double counting across adjacent windows while disclosing pipeline momentum inherited from the prior window.
- `carryover_in_flight`: tasks started in $[T_0, T_1)$ that remain `in-progress` or `review` (unmerged) at $T_1$.

### 2.6 Staffed sessions, resident cycles, usage and empty wakes

Coordination cost is tracked separately from drain worker execution cost and kept side by side across the two architectures:

- **Formation seats and replacements.** Reconcile `formation roster show --json` with actual room joins (`formation mail who --json` / room join audit) and `scribe group show <room>`:
  - `logical_seats_staffed`: distinct roster seats that joined during the shift.
  - `backing_sessions`: distinct host conversation/thread IDs bound to those seats. A mid-shift takeover (`--replace` / `rebound: true`) increments `replacements` and `backing_sessions`, leaving `logical_seats_staffed` unchanged.
  - `reinforcements_added`: seats added after initial shift startup.
  - `session_usage`: sum of `input_tokens`, `output_tokens`, `cache_read_tokens` and `turns` across backing sessions that expose verified usage, paired with **`usage_coverage = measured_sessions / backing_sessions`**. Any session without host or Scribe transcript metrics (for example, a session registered in Scribe group `g-nn` whose provider transcript was not cataloged or refused backfill) is listed under `missing_usage_sessions` and marks the total `partial`.
- **Orbit residents (side-by-side Orbit path).** Read from owner `orbit.resident.metrics` and mandate `resident.checkpoint` comments over $[T_0, T_1)$: `mandates_active`, `cycles_total`, `progress_cycles`, `waiting_cycles`, total cycle occupancy seconds, and resident `input_tokens`, `output_tokens` and `cache_read_tokens`.
- **Wakes with no action (`empty_wakes`).**
  - *Formation seat:* a recorded model wake (triggered by a watch alert envelope, seat mail delivery, or scheduled timer turn) whose completed turn produced zero repository/tracker mutations, zero advisory/request answers, and zero new escalations. A background shell command waiting on `formation mail inbox --wait` or a watch probe script that exits clean without invoking a model turn consumes **zero model wakes** (`0`). A model session with no turn log or handoff wake count is reported `not_measured`.
  - *Orbit resident:* a `resident.checkpoint` with `outcome == "waiting"` whose actions only renew existing heartbeat status or unchanged warning notices under the same wake digest.

## 3. Matched seven-day baseline comparison

The [Formation overview](../0-formation/1_overview.md#how-we-know-it-works) sets a one-week rule: a formation that does not lower the questions reaching the operator per task shipped after a week of use is changed or dropped. This design preserves the **seven-day (`168h` UTC) window** per cohort because single-day shifts suffer severe carryover variance and weekday/weekend skew, while adding explicit matching guards so an invalid week is flagged rather than misread.

### 3.1 Cohort definitions and matching criteria

Both windows run over the **exact same owner workspace set $W$**:

- **Cohort F (`formation_staffed`):** 7 consecutive UTC days in which daytime coordination uses staffed Formation shifts (closing out into overnight residents where configured, with daytime vs. overnight sub-windows segmented in the manifest as well as rolled up across the full 168 hours).
- **Cohort B (`solo_plus_residents`):** 7 consecutive UTC days in which the operator uses at most one solo interactive session plus Orbit residents, with no multi-seat Formation room active for $W$.

Before comparing headline ratios, the report evaluates five predeclared matching tolerances:

| Dimension | Recorded evidence | Matched tolerance for a valid comparison |
| --- | --- | --- |
| Schedule & active hours | Operator active-day count and total active hours per 7d window | Same weekday/weekend count (7 days each) and active operator hours within $\pm 25\%$ |
| Intake & starting backlog | Ready `backlog` at $T_0$, tasks filed in $[T_0, T_1)$, complexity shares (`low`..`xhard`) | Both cohorts ship $\ge 15$ verified tasks across $W$; `hard`+`xhard` share within $\pm 15$ percentage points |
| High-stakes task mix | Share of tasks carrying `design`, `breaking-change`, `security` or `release` tags | High-stakes share within $\pm 10$ percentage points (or stratified ratio reported alongside overall ratio) |
| Drain & sweep policy | `auto_fix`, `approve_proposed`, drain concurrency and active sweep routines | No unrecorded change; material policy flips (for example enabling `approve_proposed` mid-week in one cohort only) mark `confounded` |
| Material incidents | Owner-host downtime, provider-wide quota outage, or $>12\text{h}$ red-base freeze | No asymmetric outage $>12\text{h}$; otherwise affected hours/workspaces require documented sensitivity check or `insufficient_evidence` |

### 3.2 Comparison outputs and decision outcomes

The comparison report prints both cohorts side by side — never a bare percentage delta — and assigns one of four deterministic outcomes:

| Verdict | Condition | Operational consequence |
| --- | --- | --- |
| `favors_formation` | Required ask + delivery coverage `complete` in both windows, matching tolerances met, $\text{den}_F \ge 15, \text{den}_B \ge 15$, and $\text{ratio}_F < \text{ratio}_B$ (with stratified non-high-stakes check confirming the drop is not due to fewer design/breaking tasks) | Keep the tested Formation lineup for $W$; inspect secondary token and empty-wake overhead to trim idle ranks |
| `favors_baseline` | Required coverage `complete`, matching met, $\text{den}_F \ge 15, \text{den}_B \ge 15$, and $\text{ratio}_F \ge \text{ratio}_B$ | Resize, simplify or drop the staffed unit shape per the overview's one-week rule |
| `undefined_zero_shipped` | Either cohort has `verified_shipped_tasks == 0` | Ratio comparison undefined; report raw `operator_asks` and carryover only |
| `insufficient_evidence` | Any required ask or delivery source is `missing`, unlinked direct asks exceed coverage, or a predeclared matching tolerance fails | Do not declare a winner; fix the missing capture seam or repeat the confounded window |

## 4. Fixture replay

Before any field pilot runs, the metric evaluator (or manual pilot worksheet) must reproduce the exact deterministic output below on one synthetic fixture (`fixture-shift-roi-v1`) modeled on observed shift and resident artifacts:

### 4.1 Staffed shift close-out fixture (`Cohort F`, 8-hour shift slice on `hm_owner01/ws_alpha`)

**Inputs in fixture:**

1. **Asks and requests:**
   - `req-04` (Formation request, class `direction`): opened in the previous room, reached `waiting: admiral` yesterday, carried into today's room via `request carry`, still waiting at close.
   - `dr-alpha-09` (Orbit revision-bound act request to reject two already-landed proposals): raised on `ws_alpha` at `03:10Z`, notified by `alpha-0-capt` to `0-chief` in Formation mail receipt `12` (`--record dr-alpha-09`), and cited on `alpha-0-capt`'s assignment. Unanswered at close; contemporaneously operator-only (`floor` / revision-bound act).
   - `req-19` (Formation request, class `ship`): opened by `alpha-1-sgt` at `04:00Z`, passed to `alpha-0-capt`, settled by `alpha-0-capt` at `04:06Z` under standing captain `ship` grant. Reopened at `05:20Z` (`req-19#reopen-1`) after discovering a breaking CLI flag change (`class: breaking`), passed through `0-chief` to `waiting: admiral` at `05:25Z`, settled by the admiral at `05:40Z`.
   - `chat-ask-02` (direct operator-ask receipt on `0-chief` assignment at `06:15Z`): `0-chief` asked the admiral in chat whether to promote a routine bugfix (`task-212`) that `alpha-0-capt` already held `ship` authority to promote.
2. **Attention probe stream on `hm_owner01/ws_alpha` (poll interval `120s`):**
   - `02:35:00Z` healthy read: `pilot_warning` on `task-104` appears (`fingerprint: fp1`, `severity: medium`).
   - `03:15:00Z` healthy read: `pilot_warning` on `task-104` mutates (`fingerprint: fp2`, `severity: high`).
   - `03:17:00Z` read returns `degraded: ["unreachable_destination: hm_follower01"]` and `items: []` (simulated transient / degraded read).
   - `03:19:00Z` healthy read: `pilot_warning` on `task-104` still present (`fp2`).
   - `03:41:10Z`: Orbit task history on `task-104` records repilot clean transition; `03:43:00Z` healthy read shows `items: []`.
   - `04:10:00Z` healthy read: `ci_red` on `branch:agent-main` opens; watch is paused at `04:12:00Z` for 40 minutes during manual maintenance and resumed at `04:52:00Z` (`items: []`), with no workflow timestamp captured in the fixture slice ($\Delta = 2,400\text{s} > 300\text{s}$).
3. **Completions in `[02:30Z, 10:30Z)`:**
   - 10 drain-delivered tasks with verified commits on `agent-main` (2 of which had `started_at < 02:30Z`).
   - 1 manual hotfix PR merged to `agent-main` at `05:50Z` by `alpha-0-capt` with verified forge `mergedAt` and task link.
   - 3 `done`/`review` tasks with zero repository diff (`0-chief` assignment, `0-advisor-2` record, `alpha-0-capt` assignment).
4. **Staffing, replacements, usage and wakes:**
   - Roster seats joined: `0-chief`, `0-advisor-2` (replaced mid-shift `sess-a1 -> sess-a2`, `rebound: true`), `alpha-0-capt`, `alpha-1-sgt`. No mid-shift reinforcements.
   - Usage available for `0-chief`, `sess-a1`, `sess-a2`, and `alpha-1-sgt` (`1,420,000` input, `210,000` output, `9,800,000` cache-read tokens across 4/5 backing sessions). `alpha-0-capt` joined Scribe group `g-example` by UUID, but Scribe refused transcript backfill (unsupported thread shape) and host usage was not exported.
   - `sess-a2` ran three 15-minute `formation mail inbox --wait 900` shell polls that expired with `{"messages":[]}` (no inbound mail, `3` timer-wake turns with zero domain actions before watch stop); `alpha-0-capt` wake log missing.

**Expected deterministic close-out derivation (`Cohort F` slice):**

| Field | Computed value | Rule exercised |
| --- | --- | --- |
| `operator_asks` | **`3`** (`dr-alpha-09`, `req-19#reopen-1`, `chat-ask-02`) | `req-04` excluded as prior-window carry (`carried_open = 1`); `dr-alpha-09` + mail receipt `12` merged to 1 episode; `req-19` initial captain settlement excluded, breaking-change reopen counted once |
| `settleable_lower` | `{yes: 1, no: 2, unknown: 0}` | `chat-ask-02` classified `yes` (`alpha-0-capt` held `ship`); `dr-alpha-09` (act gate) and `req-19#reopen-1` (`breaking`) classified `no` |
| `verified_shipped_tasks` | **`11`** (`carryover_landed: 2`, `no_diff_completions: 3`) | 10 drain + 1 forge-verified manual merge; 3 no-diff coordination records excluded from denominator |
| `asks_per_shipped_task` | **`0.273`** (`3 / 11`) | Required ask and delivery coverage complete |
| `settlements_by_tier` | `{sergeant: 0, captain: 1, chief: 0, admiral: 2, unresolved: 2}` | Initial `req-19` credited to `captain`; `req-19#reopen-1` (`hop_count = 2`) and `chat-ask-02` credited to `admiral`; `req-04` and `dr-alpha-09` remain `unresolved` |
| `attention_clearance` | `opened: 2, cleared: 2, exact_or_bounded_n: 1, censored_n: 1, median_clear_seconds: 3970` (`66m10s`) | `task-104` severity change (`fp1 -> fp2`) kept 1 episode; `03:17Z` degraded probe ignored; `03:41:10Z` exact source timestamp gives `3,970s`; `ci_red` ($\Delta = 2,400\text{s}$) marked `interval_censored` and excluded from exact median |
| `staffing_and_usage` | `logical_seats: 4, backing_sessions: 5, replacements: 1, reinforcements: 0, usage_coverage: "4/5 (partial)"` | `0-advisor-2` takeover counted as 1 seat / 2 sessions; `alpha-0-capt` missing transcript marks usage `partial` (never `0` tokens) |
| `empty_wakes` | `measured_empty_wakes: 3` (`coverage: "4/5 seats"`, `alpha-0-capt: not_measured`) | Expired wait turns that woke `sess-a2` with no mail count as 3 empty model wakes; uncovered `alpha-0-capt` marked `not_measured` |

### 4.2 Resident tour dry-run mapping (`Orbit` evidence schema check, non-comparative)

Applying the baseline reader to a real 18h27m resident tour structure (19 checkpoints on one workspace: 9 `progress`, 10 consecutive `waiting` cycles on an identical wake digest; `2,302,606` input, `479,909` output and `25,215,821` cache-read tokens; `54m18s` cycle occupancy; 3 raised `dr-*` escalations; 63 workspace PRs merged by the workspace drain while the resident authored 2 unblocker tasks and 1 shortfall acceptance) produces:

- `operator_asks = 3` (`settleable_lower`: `{yes: 0, no: 3, unknown: 0}` — environment secret, already-landed proposal rejection lacking resident right).
- `verified_shipped_tasks = 63` (credited to the **workspace cohort**, with resident direct contribution recorded separately as `resident_unblockers_landed = 2, shortfall_acceptances = 1` so resident observation is never misattributed as direct resident implementation).
- `resident_cycles = {total: 19, progress: 9, empty_wakes: 10}` and `resident_usage_coverage = "19/19 checkpoints (complete)"`, isolating the exact cost of the 10 unchanged-digest waiting wakes (`773,112` input, `128,325` output, `4,358,958` cache-read tokens).

*(Note: a single 18.5-hour tour validates the read-only Orbit evidence parser only; comparative verdicts require the matched seven-day windows in §3.)*

## 5. Bounded pilot plan

No runtime code, database migration or live skill edit ships before the pilot validates the contract:

1. **Stage 0 — Fixture and historical read-only dry run (1 day, zero live shift changes).**
   - Validate the JSON manifest and worksheet rules on `fixture-shift-roi-v1` (§4.1) and one completed historical shift + resident mandate read back from owner records.
   - Pass gate: two independent agent readers produce identical `operator_asks`, `verified_shipped_tasks`, `attention_clearance` and `insufficient_evidence` flags from the same raw inputs.
2. **Stage 1 — Matched 2 × 7-day field pilot (14 UTC days, read-only close-out collection).**
   - **Start condition:** operator names the fixed workspace cohort $W$ and cohort order (Window 1: 7 days `formation_staffed`; Window 2: 7 days `solo_plus_residents`, or reverse) and freezes drain automation flags (`auto_fix`, `approve_proposed`, sweep schedules) for $W$.
   - **Collection owners:** each workspace captain writes its owner-backed workspace slice at shift close (Cohort F); a single read-only audit pass compiles the daily owner slice at `08:00Z` during Cohort B using the identical Orbit/forge queries; `0-chief` (or the Cohort B audit owner) reconciles the 7-day window manifest.
   - **Retention:** raw manifests and per-episode tables are stored as task artifacts on the chief's / pilot epic's assignment in the coordination workspace and under `~/.formation/rooms/<room>/roi/` locally for local verification.
   - **Early-stop / insufficiency rule:** stop comparative scoring and emit `insufficient_evidence` (preserving raw diagnostic counts) if $>20\%$ of active operator hours in either window lack direct-ask receipt coverage, if an unplanned owner-host or provider outage exceeds 12 consecutive hours in one cohort only, or if either window ships fewer than 15 verified tasks across $W$.
3. **Stage 2 — CLI and skill integration (only after Stage 1 sign-off).**
   - If the contract holds without manual ambiguity in Stage 1, file implementation tasks to add deterministic Formation close-out report generation (`formation status --roi` / `roster close` summary) and update `plugin/skills/formation/references/close-out.md`.

## 6. Concerns & Honest Limitations

- **Direct chat asks remain the softest capture seam.** Formation requests and Orbit `dr-*` records are durable by construction, whereas an ad-hoc question typed in an uncataloged chat leaves no store row unless the seat writes an `operator-ask` receipt. Opted-in Scribe transcripts audit this seam where enabled; without either, direct-ask coverage must be marked `partial` or `missing`.
- **Carryover boundary effects.** A seven-day window shrinks boundary carryover compared with a single eight-hour shift, but multi-day epics started in Cohort F and landed early in Cohort B can still leak throughput across adjacent weeks. Reporting `carryover_landed` and `carryover_in_flight` explicitly makes any boundary skew visible before acting on a close call.
- **Provider usage heterogeneity.** Orbit resident checkpoints record exact per-cycle input, output and cache-read tokens from the runner, whereas interactive desktop hosts (Claude Desktop, Codex Desktop, Antigravity) expose uneven local token telemetry when Scribe session passes are off. Token totals therefore serve as a secondary diagnostic guardrail with explicit `M/N` session coverage, not the primary denominator.
- **Open choices for the operator before Stage 1 starts:**
  1. *Workspace cohort $W$ and window order:* run on `{orbit, formation, scribe, canon}` with 7 days staffed Formation followed by 7 days solo + residents (recommended: matches current daily multi-repo operations).
  2. *Counterfactual adjudicator:* assign an independent `0-advisor` pass at close-out to grade `settleable_lower` against contemporaneous grants rather than letting `0-chief` grade its own escalations (recommended: independent advisor pass).
  3. *Pilot receipt discipline:* require `0-chief` and `captains` during the 14-day pilot to append a one-line `operator-ask` receipt on their assignment whenever they put a choice directly to the operator in chat without a Formation request or Orbit `dr-*` (recommended: yes, required for `complete` ask coverage).

## Task References

No public issue or pull request is cited yet.
