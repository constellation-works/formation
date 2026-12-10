---
title: Formation — Seat card design
owner: advisor
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: seat-card
doc_role: design
type: design
summary: Schema change, stored-vs-live split, CLI commands, write authority, cross-provider card fetch and impacted contracts for room-stored seat cards.
tags: [seat-card]
paths: ["crates/formation-store/src/**", "crates/formation-core/src/app/**", "crates/formation/src/**"]
related_features: [role-reference, roster, delegated-authority, rule-catalog, seat-folder, seat-home, shift-messaging]
related_artifacts: []
---

# Formation — Seat card design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

This design specifies how Formation stores chief-written seat-card lines in a room, assembles complete seat cards live from room state, guards card writes, and lets an operator-started session on Claude, Codex or Antigravity obtain its card from a seat name and room alone. It keeps the canonical printed layout of [`assets/seat-card.md`](../../../plugin/skills/formation/assets/seat-card.md) so a seat started by the chief or by the operator reads the same structure. Code, skill edits and task filings wait on design approval.

## 1. Stored versus live lines

A seat card has two halves: **room facts** that already belong to the roster, authority or rule layer, and **chief-written lines** that only the assigning seat knows for the day. Nothing read live is duplicated in `seat_card`, so re-applying the roster, adding a grant or loading rules updates every subsequent `card show` immediately.

Code inspection of the current store (`crates/formation-store/src/repository/roster.rs`, `contract/roster.rs`, `driver/sqlite/schema/seat.rs`) reveals four gaps between what `assets/seat-card.md` prints and what `inbox.sqlite3` persists today:

1. `roster.json` already carries `routes: [{from, to}]`, and `app/roster/rule.rs` validates them, but `RosterSeats::replace` discards `routes` instead of storing them.
2. `roster_seat` stores `record`, `model` and `effort`, but has no `crew` column.
3. `roster_seat.workspace` stores the short workspace identifier (such as `orbit`), not the tracker selector (`hm_<owner>/ws_<name>`), repository (`owner/name`) or base branch.
4. Neither `skill` nor `house_rules` paths are stored in the room (`house load` reads JSON from stdin and never sees either path).

All four are shift-wide roster facts entered once at start, not per-seat prose. Closing them in `roster apply` (roster wire version 3, §2) keeps every live line genuinely live without adding a second setup command.

| Card line | Source | Live or stored | Notes |
| --- | --- | --- | --- |
| Opening two lines (`You are <seat>…`, `Read the Formation skill…`) | `roster_seat` (`name`, `role`, `workspace`) + room name | Live | Role file is always `references/role-<role>.md` (matching `scripts/check-skill.py`) |
| `skill:` | `room_context.skill` (roster v3) | Live (room-wide) | Absolute path to the Formation skill directory; omitted when unset |
| `house rules:` | `room_context.house_rules` (roster v3) | Live (room-wide) | Absolute path, or `none` when unset |
| `title:` | `seat_card.title` | **Stored** | Required on `card set`; `<seat>: <short role or scope>` |
| `unit:` | `seat_card.unit` | **Stored** | Optional; omitted for roles without a unit |
| `group / room:` | Room identifier | Live | Always present |
| `record:` | `roster_seat.record` + `roster_seat.crew` | Live | `<record>, crew \`<crew>\``; omits `, crew …` if `crew` is null; omits line if `record` is null |
| `workspace:` | `roster_seat.workspace` + `roster_workspace` (`selector`, `repo`, `base`) | Live | Prints `<selector>, repo <repo>, base <base>` when v3 metadata exists, else the roster `workspace` name; omitted when seat has no workspace |
| `model:` | `roster_seat.model` + `roster_seat.effort` | Live | `<model> (<effort>)` or `<model>`; omitted when both are null |
| `reports to:` | `roster_seat.reports_to` + parent's `seats.session_id` | Live | `admiral` when `reports_to` is null; appends `(<session_id>)` only when the parent has joined with a recorded session id |
| `may message:` | `roster_route` (`WHERE from_seat = ?`) + targets' `seats.session_id` | Live | Sorted target seats (with `(<session_id>)` when known); omitted if no routes exist for the seat |
| `repair mode:` | `seat_card.repair_mode` | **Stored** | Optional enum: `on` or `off`; omitted when null |
| `attention:` | `seat_card.attention` | **Stored** | Optional; omitted for roles that do not own workspace attention |
| `home:` | `seat-home` receipt/check (future) | Live (future) | Omitted until [seat-home](../seat-home/2_design.md) ships; then `<path>` when `current` else `none`, never stored in `seat_card` |
| `settles:` | Effective authority resolver (`app/grant`) | Live | Same resolution as `formation grant list --seat <seat>`; prints `nothing (\`formation grant list --seat <seat>\`)` when empty |
| `rules:` | Active rule binder (`app/grant/binding.rs`) | Live | `` `formation rule list --seat <seat>` (<n> rules) ``; never embeds rule bodies |
| `handoff:` | `seat_card.handoff` | **Stored** | Optional; two or three lines from the previous group's summary, or `none` |
| `open items:` | `seat_card.open_items` | **Stored** | Optional; attention counts or `none` |
| `order:` | `seat_card.order_text` | **Stored** | Optional; chief's standing order for the seat |
| `done:` | `seat_card.done` | **Stored** | Optional; completion/handoff condition |
| Role-specific extras (`task`, `subject`, `sources`, `specialists`, `roster`) | `seat_card.<field>` | **Stored** | Optional closed set matching `assets/seat-card.md`; unknown keys are refused |

Absent optional lines are omitted from the rendered Markdown card, matching `assets/seat-card.md`, while `--json` represents every absent optional field as `null` (`STD-01@6 §R11`).

## 2. Store schema and roster v3 (`STD-03@3`)

Formation has published release tags (`v0.1.0` through `v0.3.0`), so `STD-03@3 §R10`, `§R23` and `§R24` bind in full (the pre-release exception `§R33` does not apply).

### Append-only migration (step 27)

The current room schema (`crates/formation-store/src/driver/sqlite/schema/mod.rs`) ends at step 26 (`RULE_SCHEMA_VERSION = 26`). This feature appends one new migration, `CARD_SCHEMA_VERSION = 27`, in a new module `driver/sqlite/schema/card.rs`, without editing or reordering any earlier step (`STD-03@3 §R23`):

```sql
ALTER TABLE roster_seat ADD COLUMN crew TEXT;

CREATE TABLE roster_route(
    from_seat TEXT NOT NULL,
    to_seat TEXT NOT NULL,
    PRIMARY KEY (from_seat, to_seat)
) STRICT;

CREATE TABLE roster_workspace(
    name TEXT PRIMARY KEY,
    selector TEXT,
    repo TEXT,
    base TEXT
) STRICT;

CREATE TABLE room_context(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    skill TEXT,
    house_rules TEXT
) STRICT;

CREATE TABLE seat_card(
    seat TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    unit TEXT,
    repair_mode TEXT CHECK(repair_mode IS NULL OR repair_mode IN ('on', 'off')),
    attention TEXT,
    handoff TEXT,
    open_items TEXT,
    order_text TEXT,
    done TEXT,
    task TEXT,
    subject TEXT,
    sources TEXT,
    specialists TEXT,
    roster TEXT,
    updated_at INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1 CHECK(revision >= 1)
) STRICT;
```

### Evolution and concurrency invariants

- **Atomic writes (`STD-03@3 §R5, §R6, §R8`).** All card writes and roster updates execute inside `Store::write(...)` over `inbox.sqlite3` under the existing 5-second bounded SQLite write lock (`driver/sqlite/mod.rs`). No sidecar card files are written in the room directory.
- **Read-only snapshots never migrate (`STD-01@6 §R31`).** `Snapshot` exposes `has_card = sqlite::has_card(self.reader.version())`. On a pre-27 room opened read-only, `Snapshot::cards()` sees `has_card == false` and returns empty without upgrading the database; `roster_seat` reads treat `crew` as `None` and `routes`/`workspaces`/`room_context` as empty.
- **Version skew (`STD-03@3 §R10`).** An older binary (`<= v0.3.0`) opening a version-27 room fails closed at `cw_sqlite` because the database version exceeds its migration list. It cannot write to or silently reinterpret the newer room.
- **Roster re-apply preserves cards.** `RosterSeats::replace` replaces `roster_seat`, `roster_route`, `roster_workspace` and `room_context` atomically in one transaction and leaves `seat_card` untouched. Adding a seat or resizing a unit never wipes already-filed cards. A seat removed from the roster stops resolving in `card show` (`unknown_seat`) even if its historical row remains.
- **Closed rooms.** Writing a card to a closed room (`tx.closure()?.is_some()`) is refused with `room_closed`, matching `roster apply`. Reading cards in a closed room remains allowed.

### Roster wire format version 3

`v0.3.0` shipped `Roster` (`contract/roster.rs`) with `version: 2` and `#[serde(deny_unknown_fields)]`. Adding new wire fields therefore introduces **version 3**, while keeping versions 1 and 2 accepted unchanged (`STD-03@3 §R24`, `STD-01@6 §R35`):

```json
{
  "version": 3,
  "skill": "/abs/path/to/skills/formation",
  "house_rules": "/abs/path/to/house.md",
  "workspaces": {
    "orbit": {
      "selector": "hm_<owner>/ws_orbit",
      "repo": "owner/orbit",
      "base": "agent-main"
    }
  },
  "seats": [
    {
      "name": "orbit-0-capt",
      "role": "captain",
      "host": "claude-desktop",
      "workspace": "orbit",
      "model": "opus",
      "effort": "high",
      "record": "<task-id>",
      "crew": "opus",
      "reports_to": "0-chief"
    }
  ],
  "routes": [
    {"from": "orbit-0-capt", "to": "0-chief"}
  ]
}
```

- `roster check` accepts versions 1, 2 and 3. `roster apply` accepts versions 2 and 3 (version 1 remains check-only).
- In version 3, `skill`, `house_rules`, `workspaces` and per-seat `crew` are all optional. When `skill` or `house_rules` is supplied, validation checks it is a non-empty absolute path (no NUL or newline); `house_rules: null` or omission means `none`. Every workspace key in `workspaces` must be a valid workspace identifier (`contract::identifier`).
- Applying a version 2 roster still persists `roster_route` from its `routes` array and stores `NULL` for `crew`, `skill` and `house_rules`.

## 3. Commands and CLI surface (`STD-01@6`)

A new top-level resource noun `card` joins `mail`, `roster`, `watch`, `grant`, `house`, `rule` and `request` (`STD-01@6 §R1`), using three verbs from the shared vocabulary (`§R2`):

```sh
formation card set <seat> [--room <room>] [--as <seat>]
    (--stdin | --title <text> [--unit <text>] [--repair-mode on|off]
               [--attention <text>] [--handoff <text>] [--open-items <text>]
               [--order <text>] [--done <text>] [--task <text>]
               [--subject <text>] [--sources <text>] [--specialists <text>]
               [--roster <text>])
    [--json]

formation card show [<seat>] [--room <room>] [--as <seat>] [--json]

formation card list [--room <room>] [--as <seat>] [--json]
```

### `card set <seat>` (file and replace)

- **Upsert semantics.** Filing a card for a seat with no card creates revision `1` (`replaced: false`). Calling `card set <seat>` again replaces the whole chief-written payload atomically and increments `revision` (`replaced: true`). Because replacement is reversible by another `card set` and logged in `audit`, it does not require `--confirm` (`STD-01@6 §R5`).
- **Two mutually exclusive input modes (`§R29`).** Either field flags (requiring `--title`) or `--stdin` reading one JSON object with `snake_case` keys (`title`, `unit`, `repair_mode`, `attention`, `handoff`, `open_items`, `order`, `done`, `task`, `subject`, `sources`, `specialists`, `roster`) decoded with `#[serde(deny_unknown_fields)]`. Passing `--stdin` together with any field flag is a usage error (exit `2`, `§R20`), never silently merged.
- **Bounds (`STD-08@4 §R1`).** Single-line metadata fields (`title`, `unit`, `attention`, `task`, `subject`, `specialists`, `roster`) reject embedded newlines and cap at 512 bytes; prose fields (`handoff`, `open_items`, `order`, `done`, `sources`) cap at 4,096 bytes each; the combined stored payload caps at 12,000 bytes so the full rendered card stays bounded. Over-limit or invalid values refuse the whole write (`invalid_card`, exit `1` or `2`).
- **Output (`§R6, §R7, §R8, §R30`).**
  - JSON (`--json`, `FORMATION_FORMAT=json`, or piped auto mode matching `mail join` / `grant add`):
    ```json
    {
      "room": "g-1",
      "seat": "orbit-0-capt",
      "revision": 1,
      "replaced": false,
      "updated_at": "2026-12-10T04:00:00Z",
      "updated_by": "0-chief",
      "notified": false
    }
    ```
  - Human (TTY or `FORMATION_FORMAT=human`): `Card set for orbit-0-capt in g-1 (revision 1).` (or `Card replaced …`), naming room, seat and revision (`§R30`).
- **Mid-shift replacement notice.** If `replaced == true` and `<seat>` is already joined in `seats` (and `<seat> != updated_by`), `card set` commits one short notice envelope to `<seat>`'s mailbox in the same transaction (`"Seat card updated to revision <n> by <updated_by>; run formation card show <seat>."`), setting `"notified": true` and triggering Codex wake if applicable, matching grant-change mail. Initial filing before a seat joins sends no mail (`"notified": false`).

### `card show [<seat>]` (print)

- **Read-only (`§R31`).** Uses `Store::read_strict()` (falling back to `Store::read()` only where WAL exists without writing) — creates no files, takes no write lock and runs no migration.
- **Caller and seat resolution (`§R28, §R32`).**
  - With an explicit `<seat>` and `--room <room>` (or single active room discovery), any local caller under the same OS account may read the card, **without** having joined the room first. This is what lets a freshly opened operator session fetch its card before running `mail join`.
  - With `<seat>` omitted, Formation resolves the calling session's bound seat (or `--as <seat>`), failing with `seat_required` if neither is known.
  - Refuses `no_roster` if no roster is applied, `unknown_seat` if `<seat>` is absent from the applied roster, and `card_not_found` (exit `1`, naming the seat and room and suggesting `formation card set <seat>`) if no card has been filed yet.
- **One payload, two renderings (`§R6, §R7, §R8, §R9, §R10, §R11`).** Core builds one `CardView` struct containing:
  - top-level `room`, `seat`, `role`, `role_file`, `revision`, `updated_at` (RFC 3339), `updated_by`;
  - `live`: `{ skill, house_rules, group, record, crew, workspace, workspace_selector, repo, base, model, effort, reports_to, reports_to_session, may_message: [{seat, session_id}], settles: [...], settles_summary, rules_command, rules_count, home }`;
  - `stored`: `{ title, unit, repair_mode, attention, handoff, open_items, order, done, task, subject, sources, specialists, roster }`;
  - `rendered`: the exact Markdown card string.
  - In `Mode::Json` (`--json` or `FORMATION_FORMAT=json`), stdout receives that single JSON object (absent optional fields as `null`, never omitted).
  - In `Mode::Human` and `Mode::Piped` (resolved once in `crates/formation/src/output/common/mode.rs`), stdout receives `rendered` directly: plain UTF-8 Markdown, no ANSI escapes, no box-drawing, no width-based truncation (`§R9`). An agent calling `formation card show <seat> --room <room>` through a shell tool reads the filled card immediately and can write it straight to `<seat_dir>/card.md`.

### `card list` (coverage check)

- **Read-only (`§R31`).** Lists every seat in the applied roster in name order with its card status (`filed` or `missing`), `revision`, `updated_at`, `updated_by` and `title` (`-` when missing).
- **Modes (`§R7, §R9, §R14–R16, §R37, §R38`).**
  - `Mode::Json`: one JSON array of `{seat, role, filed, revision, updated_at, updated_by, title}` objects (unbounded list; `null` for absent fields).
  - `Mode::Human`: borderless table with two-space gutters (`SEAT  ROLE  CARD  REV  UPDATED  BY  TITLE`), short UTC timestamps (`§R38`), flexible `TITLE` truncated with `…` only when terminal width is known (`§R15, §R37`).
  - `Mode::Piped`: one tab-separated line per roster seat with no header (`§R9`).
  - Empty roster refuses with `no_roster` (`§R21`).

### Errors, help and goldens (`STD-01@6 §R19–R25, §R36`)

- All errors go to stderr, formatted as `{"code": "<snake_case>", "error": "<actionable message>"}` in machine mode and `error: <message>` in human mode (`§R19`), with exit `0` (success), `1` (refusal/failure) or `2` (usage error, `§R20`).
- Stable refusal codes: `no_roster`, `room_closed`, `unknown_seat`, `reserved_seat`, `card_not_found`, `seat_required`, `not_authorized`, `invalid_card`.
- Help text uses clap derive as the single declaration (`§R22, §R25, §R36`), uses placeholders with no tracker IDs (`§R23`), and adds `--help` and machine-output goldens checked in `make goldens` (`§R24`).

## 4. Write authority

Every session on the host runs under the operator's OS account (`STD-05@1 §R1`, [`references/authority.md`](../../../plugin/skills/formation/references/authority.md)). Formation cannot cryptographically prove whether a caller is the admiral, the chief or another seat — any process can pass `--as 0-chief` or clear its session variables in a terminal. The write check is therefore an **ownership rule and accident guard backed by an audit trail**, not a security boundary (`STD-05@1 §R5`).

### Who may run `card set <seat>`

| Caller | Allowed targets | Rationale |
| --- | --- | --- |
| Terminal operator (`Caller::Admiral`) | Any seat in the applied roster | The operator may file or fix any card directly |
| Joined seat with roster `role == chief` | Any seat in the applied roster | The chief staffs command-scope seats and captains, and updates cards on handback or resize |
| Joined seat equal to `<target>.reports_to` | Direct subordinates only | Matches `start.md`: a captain files cards for its own unit (lieutenant, sergeant, sentry) |
| Any other joined seat (including `<target>` itself) | None — refused `not_authorized` | Prevents a seat from rewriting its own brief or a peer's card; error names who may write it |
| Unjoined non-terminal caller | None — refused `seat_required` | Matches `grant` and `house load` (`app/grant/mod.rs`) |

### Why a card cannot widen authority

Even if a process spoofs `--as 0-chief` and overwrites a `seat_card` row:

1. `settles:` and `rules:` are never stored in `seat_card`; `card show` computes them live, and `grant check` / `request settle` enforce grants independently.
2. `seat-home` permissions (`home apply`) read only the version-controlled house catalog, never room state or seat cards.
3. Every `card set` records `updated_by`, `updated_at`, `revision` and an `audit` row (redacting free-text body values and distinguishing terminal vs session callers), and replacing a joined seat's card mails a notice visible in `mail log`.
4. As `SKILL.md` and `references/authority.md` already state, a seat card grants no authority by itself and does not authorize host actions outside grants.

## 5. How a session obtains its card

### Recommended mechanism: explicit `formation card show`

The operator opens a new session on **Claude**, **Codex** or **Antigravity** and types one short line (copied from the chief's summary or typed directly):

```text
You are <seat> in formation <room>. Run `formation card show <seat> --room <room>` and follow the card.
```

What happens on each provider:

| Provider / start path | How the seat receives its card | First-turn sequence |
| --- | --- | --- |
| **Claude** (chief-started via `start_session`) | Chief files the card with `formation card set <seat>`, runs `formation card show <seat>`, and passes the printed card as the opening message (saving one tool call on turn 1). | Reads card in prompt → retitles chat → joins Scribe & Formation mail → writes `<seat_dir>/card.md` (or runs `formation card show > "$seat_dir/card.md"`) → claims record. |
| **Claude** (operator-started chat) | Operator types the one-line prompt naming seat and room. `SKILL.md` step 1 (and the prompt itself) directs the seat to run `formation card show <seat> --room <room>`. | Runs `card show` → reads role file named on line 2 → joins Scribe & Formation mail → saves `<seat_dir>/card.md` → claims record. |
| **Codex** (operator-started desktop chat or `spawn_agent`) | Same one-line prompt for operator-started chats; for `spawn_agent`, parent passes `formation card show <seat>` output or the one-line command. | Runs `card show` (or reads pasted output) → reads role file → joins Scribe & Formation mail → saves `<seat_dir>/card.md` → claims record. |
| **Antigravity** (operator-started conversation) | Operator types the one-line prompt naming seat and room. | Runs `card show` → reads role file → retitles conversation → joins Scribe & Formation mail → saves `<seat_dir>/card.md` → claims record. |
| **After compaction or refresh** (any provider) | Seat re-reads `<seat_dir>/card.md` or runs `formation card show` (no arguments needed once bound) to pick up live authority/rule updates and any mid-shift card replacement. | Single read-only call, zero hand-retyping. |

Because the printed card's first two lines name the role file and `skill:` gives the absolute skill directory, the one-line prompt works even when a host did not pre-load `SKILL.md` on the opening message.

### Why hook delivery is NOT used for seat cards

The design explicitly rejects delivering the seat card through `formation hook` across Claude, Codex and Antigravity:

1. **Turn-1 chicken-and-egg across all three providers.** `UserPromptSubmit` (Claude/Codex) and `PreInvocation` (Antigravity) fire *before* the model executes any tool on turn 1. A brand-new operator-started session has no session pointer (`~/.formation/sessions/<session_id>`) yet, so the prompt hook cannot know which room or seat the session belongs to and prints `{}`.
2. **Stop-hook delivery would burn a second turn and break qualification rules.** Waiting until the seat calls `mail join` and then delivering the card via `Stop` forces an extra model turn after turn 1 (`CP-4`), leaves the seat without its role file or `title` during turn 1, and collides with the repository rule requiring exact-host qualification before claiming hook delivery: Antigravity's `Stop` continuation is **unverified** (Trial 10 in [shift-messaging](../shift-messaging/2_design.md#verification) has not run, and [`provider-antigravity.md`](../../../plugin/skills/formation/references/provider-antigravity.md) notes an unruled-out continuation loop).
3. **Hook budget and trust churn.** Hook output shares an 8,000-character budget (about 2,500 tokens on Codex) with unread mail, and modifying `plugin/hooks/codex.json` would force the operator to re-trust Codex hooks for zero gain.

`formation mail join` also does **not** write `<seat_dir>/card.md` or append card text to its JSON response: doing so would break the [seat-folder](../seat-folder/2_design.md) invariant ("The seat writes there. Formation never reads, lists or deletes what is inside"), conflate `mail` with `card` (`CP-7`), and force a seat to join mail before even reading which role it holds.

**Shift-messaging impact:** None. This design claims no new host wake or hook delivery capability, so [shift-messaging/2_design.md](../shift-messaging/2_design.md) stays unchanged.

## 6. Changes to existing designs and skill files

When this feature is implemented, the following designs and skill files change (plus `docs/design/0-formation/1_overview.md`, which adds this folder to the feature map in the design PR):

### Existing designs

| Design doc | What changes |
| --- | --- |
| [docs/design/role-reference/2_design.md](../role-reference/2_design.md) (§Seat card) | Notes that `seat_card` in the room owns stored card lines and `card show` renders the `assets/seat-card.md` template with live fields (including `model:`); links here instead of describing manual hand-filling. |
| [docs/design/delegated-authority/2_design.md](../delegated-authority/2_design.md) (§Who settles a class) | Replaces hand-copying `grant list --seat` into the card's `settles:` line with live computation by `card show`. |
| [docs/design/rule-catalog/2_design.md](../rule-catalog/2_design.md) (§5 Where a seat meets its rules) | Replaces hand-copying the `rules:` count into the card with live computation by `card show`; the line still prints command and count, not rule bodies. |
| [docs/design/seat-home/2_design.md](../seat-home/2_design.md) (§5 At start, §10 Skill changes) | Clarifies that once `seat-home` builds, `card show` computes `home:` live from the `seat-home` receipt/check (`<path>` when `current` else `none`) rather than storing it in `seat_card`. |
| [docs/design/roster/2_design.md](../roster/2_design.md) (§What the room holds) | Documents roster version 3 (`skill`, `house_rules`, `workspaces`, per-seat `crew`) and persisted `roster_route`. |
| [docs/design/seat-folder/2_design.md](../seat-folder/2_design.md) | **Unchanged** — explicitly retains the invariant that Formation never writes inside `<seat_dir>/`; the seat still saves `<seat_dir>/card.md` itself. |
| [docs/design/seat-protocol/2_design.md](../seat-protocol/2_design.md) | **Unchanged** — `handoff:` stays as specified. |
| [docs/design/shift-messaging/2_design.md](../shift-messaging/2_design.md) | **Unchanged** — no new hook or wake capability is introduced or claimed. |

### Skill files and repository documentation

| File | What changes |
| --- | --- |
| `plugin/skills/formation/SKILL.md` | Step 1 adds the fetch path: a seat given only a seat name and room runs `formation card show <seat> --room <room>`, then opens its role file and follows First turn. |
| `plugin/skills/formation/assets/seat-card.md` | Adds `model:` line; marks stored (`card set`) versus live (`card show`) lines; documents that `formation card show <seat>` renders this exact template. |
| `plugin/skills/formation/references/start.md` | Step 5 writes roster v3 (`skill`, `house_rules`, `workspaces`, per-seat `crew`); step 8 drops per-seat `grant list --seat` and `rule list --seat` transcription; step 9 files cards via `formation card set`, passes `card show` output to chief-started seats, and gives the operator the one-line `card show` prompt for operator-started seats. |
| `plugin/skills/formation/references/role-chief.md` | First turn step 7 and Duties (seat additions, resizes, planned handback `attention:` rewrites) use `formation card set` and `formation card list`. |
| `plugin/skills/formation/references/role-captain.md` | Unit staffing uses `formation card set <subordinate>` (authorized by `reports_to`) and `formation card show <subordinate>`. |
| `plugin/skills/formation/references/role-advisor.md`, `role-aide.md`, `role-lieutenant.md`, `role-sergeant.md`, `role-sentry.md`, `role-specialist.md` | First turn notes fetching the card with `formation card show <seat> --room <room>` when started from a one-line prompt and saving it to `<seat_dir>/card.md`; Refresh and close notes `formation card show` refreshes live lines after compaction or replacement. |
| `plugin/skills/formation/references/run.md` | Mid-shift seat additions, unit resizes and handbacks update `roster.json`, re-apply and run `formation card set` for affected seats. |
| `plugin/skills/formation/references/continuity.md` | Post-compaction recovery may re-run `formation card show` alongside `<seat_dir>/card.md`. |
| `plugin/skills/formation/references/roster.md` | Documents roster v3 fields and persisted `routes`. |
| `plugin/skills/formation/references/provider-claude.md`, `provider-codex.md`, `provider-antigravity.md` | Operator-started session instructions use the one-line `formation card show` bootstrap instead of pasting full card blocks. |
| `plugin/skills/formation/evals/cases.md` | Adds cases for `card set` / `card show` and booting an operator-started seat from seat name + room alone. |
| `docs/usage.md` | Documents `formation card set`, `show`, `list` and the operator one-line start prompt. |
| `CLAUDE.md` | Adds a `Seat card` row to the Contract footprints table. |

## 7. Build and verification

### Build stages

1. **Store and roster v3.** Append migration 27 (`seat_card`, `roster_route`, `roster_workspace`, `room_context`, `roster_seat.crew`), add roster v3 decoding/validation while preserving v1/v2, persist `routes` on `roster apply`, and add `CardRead`/`CardMut` repositories.
2. **Core and CLI.** Implement `app/card` (`set`, `show`, `list`), write-authority checks, mid-shift replacement mail notice, live card assembly (`CardView` + Markdown renderer), `command/card` and `output/card`, plus CLI help/output goldens (`make goldens UPDATE=1`).
3. **Skill and docs.** Update the skill files, `docs/usage.md`, `CLAUDE.md` and the companion design docs listed in §6; verify `make ci`.

### Verification

| Result | Check |
| --- | --- |
| Migration is additive and read-only safe | Open a pre-27 fixture room read-only with `card show` and `card list`: schema version is unchanged and no WAL/file is created; `card set` upgrades cleanly to v27. |
| Roster v1 and v2 stay compatible | `roster check` accepts v1/v2/v3; `roster apply` accepts v2 (persisting `routes` with null `crew`/`skill`/`house_rules`) and v3; re-applying a roster preserves existing `seat_card` rows. |
| Live lines never go stale | File a card once, then add a day grant, load rules, join a parent seat and re-apply roster with a new record: `card show` reflects every change without re-running `card set`. |
| Stored lines replace cleanly | Run `card set` twice for one seat: revision increments `1 -> 2`, `replaced: true`, and if the seat is joined it receives one notice envelope. |
| Write authority guards non-owners | `card set` succeeds for terminal admiral, joined chief and `<seat>`'s `reports_to` parent; refused `not_authorized` for `<seat>` itself or a peer, and `seat_required` for an unjoined non-terminal caller. |
| Unjoined seat fetches its own card | In a fresh environment with no session pointer and no `--as`, `formation card show <seat> --room <room>` prints the complete Markdown card and exits `0`. |
| Strict input and output contracts | Passing `--stdin` with a flag or an unknown JSON key exits `2`; `--json` emits `null` for absent optional fields; `make goldens` and `make ci` pass. |

## 8. Concerns & Honest Limitations

- **Single-user host trust boundary.** Because all sessions run as the operator, `--as 0-chief` or clearing session variables in a terminal bypasses the write guard. The guard catches mistakes and creates an audit trail; it does not confine a hostile session.
- **Operator still types one line.** Unlike chief-started Claude sessions (`start_session`), operator-started Codex and Antigravity sessions still require the operator to open the chat and type or paste one short line naming the seat and room (unless a host exposes a qualified session-creation API later).
- **Binary version skew during a live shift.** Upgrading `formation` and running any write migrates `inbox.sqlite3` to version 27, after which older binaries still running in live watches or hooks fail closed (`STD-03@3 §R10`), matching the upgrade note in [shift-messaging](../shift-messaging/2_design.md#verification).
- **Whole-card replacement on `card set`.** Stage 1 offers whole-record `card set` without a separate partial `card update` verb. Updating one line mid-shift (such as `attention`) requires supplying the seat's stored fields again (readable from `card show --json`); a partial `card update` can be added later without breaking `card set` if mid-shift single-line edits prove frequent.
- **No live provider trial run for this design.** Existing code, schema, hooks and design docs in this repository were read directly; no live Claude, Codex or Antigravity session was launched to test the one-line prompt phrasing.
- **Not read for this design:** the `cw-sqlite` crate source outside this repository (its version-skew behavior is inferred from `crates/formation-store/tests/legacy.rs` and `driver/sqlite/mod.rs`), and the `seat-home` implementation (not yet built).

## Task References

No public issue or pull request is cited.
