---
title: Formation — Scaling chiefs, advisors and model-agnostic roles design
owner: advisor
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: formation-scale
doc_role: design
type: design
summary: Naming, staffing and blind routing for multiple advisors; multi-chief group segmentation, grants, requests, mail, watches and close-out; and removing model-to-role bindings.
tags: [formation-scale]
paths: ["crates/formation-core/src/app/**", "plugin/skills/formation/**"]
related_features: [0-formation, roster, delegated-authority, rule-catalog, role-reference, watch]
related_artifacts: []
---

# Formation — Scaling chiefs, advisors and model-agnostic roles design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

This design specifies how Formation scales beyond one advisor and one chief, and how it decouples roles from specific models. It is grounded in live single-chief shift load evidence and in a direct audit of Formation's store, request routing, grant scoping, mail and skill files. Code changes, skill edits and house-file updates wait on design approval.

## 1. Observed need and what is untried

### Observed need (single-chief shift, 2026-12-10)

A live shift ran one chief over five captains, two sergeants and one initial advisor, with two additional advisor seats added mid-shift on separate providers. Observed failure modes and load signals (qualitative, not timed):

| Observation | What it forces in this design |
| --- | --- |
| Every captain-to-captain fact passed through the chief (one cross-repo ruling took five outbound messages plus three follow-ups as review findings propagated). | Segment captains into dependency-clustered groups so each chief holds a bounded span (starting target: 6–8 captains), and allow direct peer-captain routes for routine work facts within or across groups while reserving chiefs for decisions and cross-group broadcasts. |
| One captain opened an admiral decision request minutes after the operator had ruled, while the ruling waited unread in the captain's inbox. | Keep rulings verifiable in room state (`request show`, `mail who` `undelivered` count) instead of assuming an unacknowledged relay was read. |
| Under relay volume the chief mistyped a task ID (which a captain repeated), ordered a script copied into four repos without checking adopted standards, and issued an invalid resident-control probe. | Lower per-chief fan-out rather than adding heavier checklists to an overloaded hub. |
| The chief compacted context once mid-shift; exact wording of earlier rulings then rested on the summary. | Smaller command spans reduce per-chief transcript churn; durable decisions stay in room requests, grants and rules. |
| Most chief turns relayed one captain's event to the operator one message at a time (operator reading load, not only chief load). | Batch non-blocking updates per chief; add an optional upper chief only when peer-chief count itself overloads the operator. |
| Two extra advisors on different models/hosts were added to run blind parallel design rounds, colliding with single-advisor assumptions and fixed model-per-role rules. | Support unbounded advisors with blind-round isolation rules and remove all model-to-role bindings. |

### What is untried

No shift has ever run:

- more than one chief or more than five captains in one room;
- a cross-group decision request or a chief-over-chief (`upper-chief`) escalation;
- a partial group close followed by a shift close in a shared room;
- a single `formation watch run` reader across dozens of captains (50 captains ≈ 100 probes);
- an automated enforcement check for blind-round isolation.

Every multi-chief mechanism below is sized for a first **two-chief trial** (for example, 6–10 captains split into two groups) before expanding toward 50 captains (`CP-2`: explore, then shape).

## 2. Multiple advisors and blind design rounds

### Naming and staffing

- **Names (`[a-z0-9-]`, max 24 chars):**
  - One advisor stays `0-advisor` (backward-compatible).
  - Additional command-scope advisors are numbered: `0-advisor-2`, `0-advisor-3`, …
  - An advisor attached to a specific group chief `<grp>` may be named `<grp>-0-advisor` (or `<grp>-1-advisor` when under a tier-1 group chief), staying within the 24-character limit.
  - Seat names **never** encode a model name or provider; actual model and effort live in `roster.json` and the chat title.
- **Roster and records:** Each advisor has its own roster entry (`role: "advisor"`, explicit `reports_to` naming its chief, actual `model`, `effort`, `host`, `record`), its own coordination-workspace task (`[advisor]: formation <group> - <seat>`, tags `advisor`, `no-drain`, explicit `crew` and `orchestrator` matching its actual model), its own Scribe group seat and its own Formation mailbox.
- **Routes:** Each advisor messages only its reporting chief (and answers the operator directly when the operator types in its chat). Advisors have **no** mail routes to each other or to captains.
- **Code readiness:** `crates/formation-core/src/app/roster/rule.rs` already allows any number of `advisor` seats, and `app/request/rule.rs` routes each advisor's requests to its `reports_to` chief. No Rust change is required to staff N advisors.

### Routing design tasks and blind rounds

- **Single-advisor default:** For an ordinary design task or advisory ask, the chief routes to one available advisor (matching current load or an operator-named host/model).
- **Multi-advisor blind round (on operator request):** The chief routes one design brief to two (or more) advisors so the operator can pick the preferred design without knowing which advisor wrote which:
  1. **Brief hygiene:** The chief sends each advisor the task ID(s) and instructs it to read **only** `description` and `acceptance_criteria` (for example, `orbit_task_show` with `fields: ["description", "acceptance_criteria"]`), never comments, plans, execution summaries or linked pull requests. Any extra direction that exists only in a comment is copied verbatim into the chief's brief for every advisor in the round.
  2. **Distinct branches and worktrees:** The chief assigns non-colliding branch names (`design/<slug>-a`, `design/<slug>-b`, …) and separate worktrees under `~/workspace/constellation/worktrees/` in the owning repository.
  3. **Isolation rules:** Advisors in the round MUST NOT read, search, list or inspect other design branches, worktrees, pull requests or other advisors' shift records for the same brief, and MUST NOT message each other. If an advisor opens a peer artifact by accident, it reports the contamination to the chief once so the chief can inform the operator.
  4. **Blind PR hygiene:** Each advisor opens a **draft pull request** whose title, body, commit messages and frontmatter (`owner: advisor`, never a model family) name no seat and no model. Advisors write **nothing** on the shared tracker task during the round; they report the draft PR number (and what they did not check) to the chief by mail only.
  5. **Symmetric clarifications:** Any clarifying question about the brief goes to the chief; the chief sends the same answer to every advisor in that round.
  6. **Selection and cleanup:** The chief presents the draft PR numbers to the operator with neutral labels (`A`, `B`, …) until selection. Once the operator picks a winner, the owning repository's captain lands the chosen PR, closes the unchosen draft PRs with a note on the task, and each advisor removes its own clean worktree at close.

## 3. Multiple chiefs and captain groups

### Segmenting captains into groups

- **Group by subject / dependency cluster (`CP-6`), not arbitrarily:** Workspaces that frequently share contracts, pull requests or cross-repo asks sit under the **same** chief so cross-workspace coordination stays inside one group.
- **Span of control:** Each captain has exactly one `reports_to` chief; each workspace still has at most one captain (`app/roster/rule.rs`). Target **at most 6–8 captains per chief** as a starting guideline (informed by the 5-captain shift evidence), not a hard validation cap in code.
- **Direct peer-captain routes:** Captains that need routine cross-repo work facts (CI status, PR links, filed task IDs) keep peer routes (`units.yaml` already lists `peers: [captain]`) instead of routing every fact through a chief. Decisions, authority checks and cross-group broadcasts stay on the chief chain.

### Naming and command topologies

Formation supports two multi-chief shapes using the same roster format (`reports_to` on every seat):

| Shape | When to use | Seat names | Who talks to the operator |
| --- | --- | --- | --- |
| **Single chief** (today) | 1 group (≤ ~6–8 captains) | `0-chief` | `0-chief`, `0-aide`, captains |
| **Flat peer chiefs** (recommended first step) | 2–4 groups | `<grp>-0-chief` (e.g., `core-0-chief`, `web-0-chief`) or `0-chief-1`, `0-chief-2`, all with `reports_to: null` | Each `<grp>-0-chief`, `0-aide`, captains as needed |
| **Upper chief over group chiefs** (optional second tier) | ~5+ groups (e.g., 50 captains across 7–8 groups) where peer-chief reading load overwhelms the operator | One top-level `0-chief` (`reports_to: null`) above `<grp>-1-chief` seats (`reports_to: 0-chief`) | `0-chief`, `0-aide` (operator may still enter any chat directly) |

The tier digit keeps its meaning from [0-formation](../0-formation/1_overview.md): tier `0` talks to the operator; tier `1` reports to a tier `0`.

```text
Flat (2–4 groups):                     Hierarchical (5+ groups):
admiral                                admiral
├─ core-0-chief                        └─ 0-chief (upper; no direct captains)
│  ├─ orbit-0-capt                        ├─ core-1-chief
│  └─ graph-0-capt                        │  ├─ orbit-0-capt
└─ docs-0-chief                           │  └─ graph-0-capt
   ├─ canon-0-capt                        ├─ docs-1-chief
   └─ site-0-capt                         │  ├─ canon-0-capt
                                          │  └─ site-0-capt
                                          └─ 0-advisor, 0-advisor-2
```

- **What sits above the chiefs:** Nothing by default for 2–4 groups. An upper `0-chief` is added only when operator reading load across peer chiefs justifies an extra tier. An upper chief commands **no captains directly** — its span is the group chiefs, shared advisors and `0-aide` — so it does not recreate the single-chief bottleneck.
- **What each chief commands:** A group chief commands only the captains whose `reports_to` names it (its **command span**), plus any advisors or specialists reporting to it.

### Cross-group requests and decisions

Code inspection of `crates/formation-core/src/app/request/rule.rs` shows that multi-chief request routing is **already built**:

- When more than one `chief` is on the roster, a captain, advisor or aide with `reports_to: null` is refused (`chief_ambiguous`), enforcing explicit group assignment.
- A captain's `request open` goes to its `reports_to` chief (`<grp>-0-chief` or `<grp>-1-chief`).
- A chief's `request pass` goes to its `reports_to` parent (`0-chief` in hierarchical mode) or to `admiral` when `reports_to` is null (flat mode and upper chief).

How a **cross-group** decision resolves:

1. Captain A (Group 1) opens a request naming workspace `all` or a workspace in Group 2 → held by Chief 1.
2. Chief 1 cannot settle outside its own command span (§4). It may ask Chief 2 for input via `formation request advise <id> --recommend <opt> --note "<why>"` (peer chiefs have mail routes to each other).
3. Chief 1 then passes the request up:
   - In **hierarchical mode**, `request pass` delivers it to `0-chief`, whose command span covers every subordinate group; `0-chief` settles within its grants or passes to `admiral`.
   - In **flat mode**, `request pass` delivers it directly to `admiral` with both chiefs' recommendations attached.

### Grants, rules and the house catalog across groups

One house catalog (`formation house load`) loads once into the room, applying to every group, with one **required code change** in grant scoping:

- **Command-span scoping for chiefs (`crates/formation-core/src/app/grant/rule.rs::scope_workspace`).** Today `scope_workspace()` returns `None` (`all` workspaces) for every `Role::Chief`, which would let Group 1's chief settle a request for Group 2's workspace. Under this design:
  - A **group chief** (a chief with at least one direct captain and no subordinate chiefs) has its rank-level `all` grants scoped to its **command span** — the set of workspaces owned by captains reporting to it (transitively). A seat-specific grant (`--to core-0-chief --workspace site`) or an explicit `all` grant to a top-level chief still applies as written.
  - A **sole chief** or an **upper chief** (a chief with subordinate chiefs) has a command span covering the union of all subordinate groups (plus `all`), preserving 100% of current single-chief behavior.
  - Checking `request settle` for a `workspace: all` request requires the settling chief's command span to cover every workspace on the roster (so in flat mode, a single group chief cannot unilaterally settle a shift-wide `all` request and must pass it to the operator; in hierarchical mode, the upper `0-chief` can settle it if its grants cover the class).
- **Rules (`app/grant/binding.rs`):** A rule with `to: ["chief"]` and `workspace: "all"` binds every chief; a workspace-scoped rule for `to: ["chief"]` binds only chiefs whose command span includes that workspace (preventing unrelated workspace rules from cluttering another group chief's list).
- **Single-group day grants:** `formation grant add --to <grp>-0-chief …` or `--workspace <ws>` works unchanged.

## 4. Rooms, rosters, mail, watches and close-out across groups

### One room per shift (until measured otherwise)

**Recommendation:** Keep **one Formation room** (`g-<n>`), **one applied roster** (`roster.json`), and **one Scribe group** (`g-<n>`) across all groups in a shift, rather than splitting into one room per group.

Why one room first:

- Cross-group mail (`core-0-chief` ↔ `docs-0-chief`, peer captains, shared advisors) works immediately with zero cross-room mail transport.
- `formation status` and `formation request list --waiting admiral` keep **one** unified operator view and decision queue across the shift.
- `formation house load` runs once and keeps one consistent grant/rule set.

### Three concrete code gaps to close in the shared room

Direct inspection of `crates/formation-core/src/app/` surfaced three single-chief assumptions that must be fixed when multi-chief code lands:

| Code anchor | Current behavior | Required multi-chief change |
| --- | --- | --- |
| `crates/formation-core/src/app/grant/rule.rs::scope_workspace` | Returns `None` (`all`) for every `chief` seat. | Scope a chief's rank grants to the transitive set of workspaces reporting to it; `workspace: all` requires covering every roster workspace. |
| `crates/formation-core/src/app/mail/send.rs::only_the_chief` | Allows any seat with `role == "chief"` to `mail send admiral`. | Allow `mail send admiral` only for a **top-level chief** (`role == "chief"` and `reports_to.is_none()`). Subordinate `<grp>-1-chief` seats reach the admiral through their parent chief via requests, matching the request-routing table. |
| `crates/formation-core/src/app/request/change.rs::carry` | Maps any carried request whose prior holder is missing to the first `chief` in alphabetical order (`roster.iter().find(\|s\| s.role == "chief")`). | Map a missing holder to the chief whose command span owns the request's `workspace`, else the sole top-level chief; if still ambiguous (`workspace: all` in flat multi-chief mode), map holder to `admiral` or require explicit mapping rather than silently picking alphabetically. |

### Roster ownership, mail, watches and close-out

- **Roster updates:** Because `formation roster apply` replaces `roster_seat` atomically as a whole document, one designated seat owns `roster.json` writes to avoid lost updates: `0-chief` in hierarchical mode, or one designated coordinating chief (or the operator) in flat mode. Other chiefs request roster edits through that owner (a future stage can add per-group or CAS roster updates if concurrent edits prove frequent).
- **Mail and delivery checks:** All chiefs, advisors and captains share the room's mailbox namespace. Before acting on an assumed broadcast or ruling, a chief checks `formation mail who` (`undelivered`) or `formation mail sent` to distinguish `stored` from `delivered` (directly addressing the inbox crossing observed on 2026-12-10).
- **Watches:** The shared `formation watch run` leased reader runs all `on` watches in the room, with captains standing by. This is sufficient for a 2–4 group trial (~10–20 captains). At 50 captains (~100 probes), a single sequential reader loop is **untried** and likely needs group-sharded watch leases or per-group rooms — deferred until measured (`CP-2`, `CP-5`).
- **Close-out:**
  - `formation-complete` typed in a **group chief's** chat closes **only that group**: stops its captains and group advisors, pauses or removes only its units' watches (`formation watch pause|remove` — **never** `formation watch stop` while other groups are active), collects its units' summaries, moves its assignment to `review`, and leaves the room and Scribe group open.
  - `formation-complete` typed in the upper `0-chief`'s chat (or as a full-shift order in flat mode) relays to every group chief, waits until every group reports `review`, then issues `formation watch stop`, `scribe group close <group>` and `formation roster close --room <group>` once.

## 5. Model-agnostic roles

### Standing rule

**No Formation role is bound to a model or effort.** A role specifies only duty, reporting line, record rules and default authority class. Any capable model on Claude, Codex, Antigravity or a headless runner may fill any role, including chief, advisor, captain, sergeant or sentry.

- **What `units.yaml`, provider tables and role files become:** Non-binding **suggestions and examples** only. They never override an operator's choice and never refuse a seat because of its model name.
- **What the roster records:** `roster.json` (`model`, `effort`) and Orbit records (`crew`, `orchestrator`) always record the model and effort a seat **actually runs**, never a table default.
- **Host constraints stay factual, not role rules:** Where a host platform enforces a mechanical limit (for example, Claude Desktop's `start_session` clamping a child's model/effort to its parent's), the provider reference documents that platform limit neutrally without naming any required model for a rank. If a host refuses to spawn a requested model, the chief reports the platform limit so the operator can launch that seat directly.

### What a chief does when an order names no model

When an operator's formation order omits models (for example, `formation trio orbit, solo scribe`), the chief picks models in this order:

1. **Operator's current words** — explicit model/effort in the order always wins (`trio orbit (model:effort)`).
2. **House file's suggested pairings** — if the operator's house file lists personal starting suggestions for ranks, apply them as defaults (never refusing if the operator names another model or host).
3. **Host inheritance / provider example** — if the house file gives no suggestion for that host/rank, inherit the spawning host's configured model for peer/heavy ranks or pick a lighter example from the provider reference for routine/watch ranks, subject only to what the host can spawn.
4. **Record actuals** — confirm what model and effort each launched seat actually received and record those actuals in `roster.json` and on the seat's tracker record (`crew`/`orchestrator`); report once if a host clamped or substituted the requested model.

### Inventory of places that today read a model as a rule

Every location found across the Formation repository and the operator's umbrella house file:

#### In Formation (`codebases/formation`) — updated in implementation tasks

| File and lines | Current rule-like text | What it becomes |
| --- | --- | --- |
| `plugin/skills/formation/assets/units.yaml` (L1, L8–9, L16, L30–31, L39–40, L50–51, L66–67, L80–81, L92–93) | Line 1 states ranks fix model and effort; every role hardcodes `claude_model`/`claude_effort`; sentry line 92 says `# always; Sonnet named in a duo means a sergeant`. | Line 1 states ranks fix duty and reporting, not model; remove binding `claude_model`/`claude_effort` fields (point to provider references for non-binding examples); remove the mandatory sentry model and model-inferred duo disambiguation (name `duo (captain, sergeant)` vs `duo (captain, sentry)` by role). |
| `plugin/skills/formation/references/provider-claude.md` (L5–14) | Table titled `Claude default`; prose enforces a fixed sentry model and infers sergeant from a model name in a duo. | Retitle table `Suggested examples (non-binding)`; remove mandatory model rules and model-inferred rank rules; retain only the factual Claude Desktop `start_session` parent-clamp platform limit. |
| `plugin/skills/formation/references/provider-codex.md` (L5–14) | Directs seats to use fixed Codex defaults per rank (`Sol`, `Astra`, `Terra`). | Relabel table as `Suggested examples (non-binding)`; state that any available Codex model ID may fill any role; retain `spawn_agent` / model-availability check. |
| `plugin/skills/formation/references/provider-antigravity.md` | No model guidance today. | Add one line stating any operator-selected Antigravity model may fill any role, recorded verbatim in the roster. |
| `plugin/skills/formation/references/units.md` (L13, L19, L21) | Lists singular `0-chief` and `0-advisor` and says provider reference sets model choices. | Add multi-chief (`<grp>-0-chief`, `<grp>-1-chief`) and multi-advisor (`0-advisor-<n>`) naming; clarify provider references give non-binding examples only. |
| `plugin/skills/formation/SKILL.md` (L8, L14, L24–25), `references/start.md` (L14–18, L28, L66), `references/role-chief.md`, `references/role-advisor.md`, `references/close-out.md` | Assume single `0-chief` and `0-advisor`; `start.md` lacks the no-model-named fallback rule. | Generalize to N chiefs and N advisors, add blind-round rules, add group close-out vs full-shift close-out, and document the chief's four-step model-selection fallback. |
| `plugin/skills/formation/evals/cases.md` (L26, L39, L54) | Line 26 expects a model-named sentry. | Update line 26 to role-based wording; keep model names in lines 39/54 explicitly as test inputs; add cases for multi-advisor blind rounds, multi-chief routing and model-agnostic orders. |
| `docs/design/0-formation/1_overview.md` (§Roles, §Rules rule 9) and `docs/design/0-formation/2_design.md` (§Ranks L46–59) | Historical design text stating ranks fix model and effort and listing fixed models per rank. | Add a cross-link noting model-to-role bindings are superseded by `formation-scale`; rule 9 remains a cost/filtering principle (`CP-4`), not a model lock. |

#### In the umbrella repository (`docs/domain/DM-01-formation-house/DM-01.md`) — operator's own diff (listed only; not changed by Formation tasks)

| Section and lines | Current rule-like text in house file | Suggested change (for operator's diff) |
| --- | --- | --- |
| `DM-01.md` §Models and effort (L80–94) | Per-rank table assigning fixed models/effort, including marking sentry as always one model. | Relabel as non-binding starting suggestions for the operator's shifts and remove `"always"` on sentry. |
| `DM-01.md` L96–102 | Rule assigning all design work to one model family and triggering chief handoff when opened on that model. | Retire/supersede in favor of model-agnostic roles and the multi-advisor convention (any advisor model may write designs). |
| `DM-01.md` L103–106 | Rule fixing sentry to one model and inferring sergeant vs sentry in a duo from a model name. | Retire; disambiguate non-default duo lineups by role name instead of model name. |
| `DM-01.md` L107 | Rule forbidding a chief below one named model from staffing captains. | Replace with the factual host rule: report only when the host's launch tool clamps a child below the requested model/effort. |

*(Line 52 of `DM-01.md` mentions crew names only as illustrative examples of recording actual crews and needs no change.)*

## 6. Build and verification

### Build stages

1. **Model-agnostic skill and multi-advisor conventions (docs/skill only, no Rust change):** Update `units.yaml`, `units.md`, `provider-*.md`, `role-advisor.md`, `role-chief.md`, `start.md`, `evals/cases.md` and `SKILL.md` for N advisors, blind-round isolation and non-binding model examples. Operator separately applies the `DM-01.md` diff.
2. **Multi-chief core guards (`formation-core`):** Implement the three code changes in §4 (`grant/rule.rs::scope_workspace`, `mail/send.rs::only_the_chief`, `request/change.rs::carry`), plus unit and CLI integration tests and updated goldens if any error text changes.
3. **Multi-chief skill procedures and two-chief live trial:** Update `start.md`, `run.md`, `close-out.md` and `role-chief.md` for flat peer chiefs and optional upper `0-chief`; run a controlled two-chief trial (6–10 captains) and record load/crossing metrics before designing watch-reader sharding or per-group rooms.

### Verification

| Result | Check |
| --- | --- |
| Multiple advisors staff and isolate cleanly | Apply a roster with `0-advisor` and `0-advisor-2` (both `reports_to: 0-chief`, different models/hosts); both join mail, open/advise requests, and eval case checks blind-round rules (description/AC only, no task comments, no seat/model in PR). |
| Group chief grants stay inside command span | Room with `core-0-chief` (commanding `orbit-0-capt`) and `docs-0-capt` under `docs-0-chief`: `grant check --seat core-0-chief --class direction --workspace orbit` succeeds, while `--workspace docs` and `--workspace all` are refused. |
| Upper chief spans all subordinate groups | Add `0-chief` above `core-1-chief` and `docs-1-chief`: `core-1-chief` `request pass` goes to `0-chief`, `0-chief` settles `workspace: all` under a chief rank grant, and `core-1-chief` `mail send admiral` is refused (`admiral_via_chief`) while `0-chief` `mail send admiral` succeeds. |
| `request carry` routes by workspace | Carry an open request for `docs` from a prior room into a two-chief room: holder maps to `docs-0-chief`, not alphabetically to `core-0-chief`. |
| Group close preserves other groups | Group close pauses/removes only that group's watches and does not call `roster close` or `watch stop`; remaining group continues receiving watch mail. |
| No binding model rules remain in skill | `scripts/check-skill.py` passes, `units.yaml` has no mandatory model locks, and eval case confirms chief handles an order with no model named and an order assigning any model to any role. |

## 7. Concerns & Honest Limitations

- **Untried above one chief and five captains.** Multi-chief segmentation, cross-group requests, upper-chief escalation and partial group close have not been run in a live shift. Treat the 6–8 captain span target and single-room threshold as starting hypotheses to measure in a two-chief trial.
- **Single watch reader ceiling at 50 captains.** One `formation watch run` process running ~100 probes in one room is untested; if probe latency or SQLite contention appears above ~15–20 captains, Formation will need per-group watch reader leases or per-group rooms (not designed here to avoid premature complexity under `CP-2`).
- **Whole-roster replacement contention.** Because `formation roster apply` replaces `roster_seat` whole, concurrent edits by peer chiefs in flat mode would race; this design relies on one coordinating chief owning `roster.json` until per-group or compare-and-set roster updates are justified.
- **Blind-round isolation is procedural, not technical.** All local sessions share filesystem and `gh` access under one OS account (`STD-05@1 §R1`). Isolation relies on advisor discipline, filtered `orbit_task_show` field projections, separate worktrees and neutral PR text, not OS sandboxing.
- **Cross-group reading load in flat mode.** Flat peer chiefs lower each chief's fan-out, but every added peer chief adds another tier-0 chat for the operator. Switching from flat to an upper `0-chief` trades direct visibility for one extra summarization hop (with the risk of context loss noted in `0-formation` rule 9).
- **Not read for this design:** live multi-room Scribe group behavior (this design assumes one Scribe group per shift, matching `DM-01.md`), and `formation watch run` internal scheduling loop beyond its single-lease architecture.

## Task References

No public issue or pull request is cited.
