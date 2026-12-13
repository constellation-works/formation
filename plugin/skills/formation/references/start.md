# Start the shift

1. Read the admiral’s unit/workspace pairs and named specialists, and establish context:
   - If the checkout's instruction file names a Formation house file, read it after this skill (order: admiral's current words, house file, skill defaults; it grants no new authority).
   - Resolve each seat’s model and effort in order, first match wins: (1) the admiral’s words in the order (keyed by role, e.g. `duo scribe (captain <model>:<effort>, sergeant <model>:<effort>)`; a bare model list no longer selects ranks), (2) the house file’s line-up for that role, (3) the skill’s example line-up for that seat’s host ([unit definitions](../assets/units.yaml), [Claude](provider-claude.md), [Codex](provider-codex.md)).
   - Record each seat’s model source (`order`, `house line-up`, `host example`). Nothing refuses, renames or ranks a seat by model. If the host lacks the named model (or none resolves), report the gap before staffing and substitute nothing.
   - Discover actual owners and registered crews with `orbit.workspace.list` and keep their host-qualified selectors.
   - Read the prior formation (`scribe group list`, `scribe group show <id>`) and the handoffs and Orbit records it names; for a still-open group use seat handoffs and report it; with none, read each workspace's latest closed orchestration assignment.
2. Read `orbit.attention` with `limit: 1` for counts and degraded sources. Then read each requested workspace's seat with `orbit.resident.list`: the seat's state (live, between shifts, paused or stopped). Captains read the items.
   - A live shift: read it with `orbit.resident.show` for its checkpoint and deadline. It returns no warn notices: read those with `orbit.notice.list` with `workspace: "<ws_selector>"`, `kind: ["warn"]` and the default open status on the shift's owner (`hm_<owner>/ws_<name>`). Report an open warn from that response only.
   - An empty seat (no live shift): record its state and that it has no shift. Do not look for or invent a mandate, checkpoint or deadline; the same owner-scoped notice read still reports any open warn.
   - A workspace has a standing seat when the list reports one for it; where Orbit reports none, only a hand-opened resident can own attention.
   - **A standing seat that owns attention** takes a solo captain or no unit. Staff no attention-owning lineup, including one whose sergeant would receive the watch, and register no `attention` watch. The seat owns attention until the admiral has paused it and the live shift is paused, stopped or ended. It does not expire. An empty seat is held the same way; with no live shift, the admiral's pause alone ends the hold.
   - When the admiral asks for an attention-owning lineup on that seat, follow **An attention-owning lineup asked for while the seat owns attention** in [running the shift](run.md#standing-seats-and-attention-ownership). Staff it only after that pause, as the temporary owner.
   - **A workspace without a seat** keeps the resident rule: hold any lineup that would register an `attention` watch until its resident is paused by the admiral or expired. If a resident starts during the shift, remove that watch before the resident takes attention back.
3. In the host-qualified coordination workspace (a house file records it), file each shift record with `crew` and `orchestrator` set together to the workspace’s registered crew matching the model that seat actually runs on (from step 1):
   - File the chief’s assignment via `orbit.task.add` with title `[orchestration]: formation <units> - <family>`, description, `acceptance_criteria`, complexity, tags `orchestration` and `formation-day`, and explicit `crew` and `orchestrator`; then claim the returned task ID in one `orbit.task.update` carrying `status: "in-progress"`, `plan`, `crew` and `orchestrator`.
   - File one proposed captain assignment per workspace via `orbit.task.add` (`[orchestration]: <ws> - <family>`, description, `acceptance_criteria`, complexity, tags `orchestration` and `<ws>`, explicit `crew`, `orchestrator`). Set its record and crew in step 5; the captain claims it from its card on first turn via `orbit.task.update` (`status: "in-progress"`, `plan`, `crew`, `orchestrator`).
   - If starting an advisor (`0-advisor-<n>`, numbered from 1 room-wide by the opening chief):
     - File its proposed assignment via `orbit.task.add` titled `[advisor]: formation <group> - <family>` with description, `acceptance_criteria`, complexity, tag `advisor`, and explicit `crew` and `orchestrator`.
     - Set the record ID and crew on its roster entry (step 5) so it claims them from its card on first turn via `orbit.task.update` (`status: "in-progress"`, `plan`, `crew`, `orchestrator`).
   - If no registered crew matches a seat’s model, tell the admiral once, leave the field as filed and note it on the record; never pick a near match.

   Use `orchestration-session` for shift records. For chief duties, use your project's installed chief or manager procedure.
4. Where Scribe is configured, open the shift group with the admiral’s typed line and join once under the seat’s name, author and rank; carry its ID as the room (`group / room` on cards). Group membership records member context under Scribe’s rules; session capture is a separate admiral opt-in. If a quote or join is refused, report once and continue staffing; retry opening on a valid typed turn and repair the seat only once its recorded identity is established.

```sh
scribe group open --kind formation --project "$project" --title "$title" --related "task:$assignment" --quote "$typed_line"
scribe group join "$group" --as "$seat" --author "$model" --role "$rank"
```

   Every captain, plus any seat with a cross-provider edge or registering, receiving or reading watches (each chief, `0-aide` relaying across providers, each advisor, shared specialists), joins Formation mail once beside `scribe group join` for its `seat_dir` and local mailbox. Same-provider messages keep native channels.

```sh
formation mail join --json
```

   Pass `"$seat" --room "$group" --json` without Scribe. Seats print cards via `formation card show` rather than saving them in `seat_dir`; `seat_dir` holds runtime files like `mute` and `held` (terminals print `Seat folder:` instead of JSON).

   After `formation mail join --json`, run this route check in the assigned session; include both in each seat’s startup instructions.

```sh
env -u FORMATION_ROOM formation mail who
```

   - The check must list the assigned seat; clearing `FORMATION_ROOM` uses the session route that the hook reads.
   - If join or the check fails, report a startup failure and repair before taking work; a pass after a failed join can reflect an earlier route.
   - For `seat_dir_unavailable` on a legacy folder, fix mode `0700` and retry. For `session_route_unrestored`, repair the session pointer and rejoin.

5. Before briefing any seat, write and apply one version 3 roster for the full lineup:
   - In `roster.json`, set `"version": 3`, optional `"skill"` (Formation skill absolute path) and `"house_rules"` (named house file absolute path), and optional `"workspaces"` keyed by `workspace` with `"selector"`, `"repo"` and `"base"`.
   - Under `"seats"`, set `name`, `role`, `host` (`claude-desktop`,
     `codex-desktop`, `antigravity` or `headless`), `workspace`, `reports_to`, `model`, `effort`,
     `record` (`null` if none) and `crew` (`null` if none), plus `routes` (`from`/`to` pairs, `[]` if none).
   - Apply with `formation roster apply --room "$group" --json < roster.json` so `card show` prints `skill`, `house rules`, `record`, `crew`, `model`, `workspace`, `repo`, `reports to` and `may message`; a check alone neither applies it nor grants authority.
   - Formation Rule 1 still applies: the roster and stored routes grant no routes or authority. Antigravity wake and notification limits are in [Antigravity mechanics](provider-antigravity.md).
   - If a seat or unit is added later, edit this file and apply the full roster again.
6. Load the house file's TOML or JSON catalog after roster apply: `FORMATION_FORMAT=json formation house load --room "$group" < <house catalog>` (versions 1–3; alias `grant load`). Operators supply house policy; Formation validates and applies it generically.
   - Loading replaces house classes, subjects, grants, rules and procedures together, leaves day grants alone, and is a no-op when already loaded.
   - A standing grant or rule changes only through that catalog, which the admiral approves as a diff.
   - A catalog cannot grant `grant` or `credentials`, change a built-in catalog class, name an unknown version, or carry a malformed rule or undeclared subject. A nonempty `remove_classes` list is refused whole, even one naming a house class: omit the class to withdraw it. A refusal is JSON on stderr; report its `code` and continue without the catalog.
   - House classes are not fixed: a class the catalog omits leaves the catalog on that load, and one it lists again takes its new definition, so its holder can change. Omission does not end a day grant: a day grant that names the class still covers it.
   - Check the load output for any `unstaffed_workspaces` and any `warnings` (a seat's rule list passing 32 rules or 8 KB).
   - Report startup duties per [seat procedures](procedures.md#start).
7. Carry open requests from the previous formation: `formation request carry --from <previous group id>`. It copies open requests with id and history, skips settled ones, and keeps any holder still on the new roster. A missing holder goes to the chief of the asker's division (`reports_to` chain, or the sole chief in a one-chief room), or `admiral` when the asker is gone or has no chief. Then `formation request list --waiting admiral` gives the queue to report in step 10.
8. Run `formation grant list` and record each active grant or withhold (`class`, `effect`, `target`, `workspace`, `limit`, `entered_by`, `source`) and loaded rule count on the shift assignment.
   - `entered_by` says who entered it; `source` says where and when the admiral gave it.
   - Do not copy `formation grant list --seat <seat>` onto `settles` or `formation rule list --seat <seat>` onto `rules`: `card show` reads both live, and `card set` reserves both. After grant-change mail, a seat sees updated `settles` on its next `card show` and still runs `formation grant check` before acting.
9. File each seat's written lines with `formation card set <seat> --room "$group"` ([seat card](../assets/seat-card.md)) for the aide, each captain, each advisor and each named specialist, then start each seat (or give the admiral for any seat he opens himself) with the seat line `formation seat <seat> <group>`.
   - Filed lines: `title`, `unit`, `repair mode`, `attention`, `handoff`, `open items`, plus role lines (`order`, `subject`, `sources`, `specialists`). Room lines (`skill`, `house rules`, `group / room`, `record`, `crew`, `model`, `workspace`, `repo`, `reports to`, `may message`, a chief's `commands`, `settles`, `rules`) come from the version 3 roster, grants and rules.
   - Select [Claude mechanics](provider-claude.md), [Codex mechanics](provider-codex.md) or [Antigravity mechanics](provider-antigravity.md) according to each seat's host.
   - Every seat, including `0-chief`, retitles its own visible chat to its `title` on its first turn using its host's provider procedure.
   - A captain owning its workspace’s attention registers `attention` (when Orbit is configured) and `ci` in the room watch set and starts `formation watch run` in the background; other captains join `formation watch run` as standbys through the shared room.
   - A captain in a resident-owned workspace registers no `attention` watch while the resident owns attention.
   - While a standing seat owns attention, its captain is solo and registers no `attention` watch. File `attention: standing seat <workspace>, shift <mandate id>` with `formation card set`, or `attention: standing seat <workspace>, <seat state>, no shift` when the seat is empty.
   - After the admiral pauses the seat and the live shift is paused, stopped or ended, file `attention: unit temporary owner (seat <workspace> paused, shift <mandate id> cannot act)` on the captain's card with `formation card set` (or `attention: unit temporary owner (seat <workspace> paused, no shift)` for an empty seat).
   - The captain files that same `attention` line on each card it sets for its unit and registers the single `attention` watch; the sentry uses the same recipient and adds no second watch.
   - Keep the chief’s fallback probes unconfigured until the seat-network design settles their recipient (`0-aide` vs `0-chief`).
   - A captain files unit cards with `formation card set` (`attention`, `title`, `order`, etc.; room lines and `house rules` come from the roster) and starts seats with `formation seat <seat> <group>`, sergeant before sentry; a lieutenant starts only when ordered. Name any missing integration and what the seat can still do.
10. Record `$group` on the chief’s assignment; keep the roster in the room, not in a record comment. Verify watches (`formation watch list` or `--json`), record each captain’s watches, reader state, and each seat workspace’s seat state and live shift on the chief’s assignment, and apply the provider’s reporting mode.
    - Tell the admiral who started (each seat’s model and source: `order`, `house line-up` or `host example`), any unstaffed model gap, carried-over items (open requests included) and what awaits.

## A divided start

With divisions ([units](units.md#divisions)), steps 1-10 are the opening chief's for its division and the room. Every chief is `0-chief-<division>`, role `chief`; every captain, advisor and the aide names its chief in `reports_to`.

- Before initial `formation roster apply`, the opening chief settles segmentation, resolves every planned seat's model and crew, files and claims its record, files its captains' (and planned advisors') assignments, and files each peer chief's orchestration record (division and units title, tags `orchestration` and `formation-day`, `crew`, `orchestrator`).
- It applies the full version 3 roster (all planned seats, chiefs' `record`/`crew`, its division's IDs, any planned advisors numbered from 1 room-wide; peer seats keep `crew`/`record: null` until filed). It loads the house catalog, carries requests, files `card set` for `0-aide`, specialists and its division (never peer chiefs), and starts them plus peer chiefs (`formation seat 0-chief-<division> <group>`).
- The opening chief reserves `0-advisor-<n>` names once room-wide from 1 (each with `reports_to` naming its chief). A peer chief reads any pre-reserved `0-advisor-<n>` seat (`reports_to` = itself) from `formation roster show`, or requests the next room-wide name from the opening chief when adding an advisor, and waits for `roster apply` confirmation before `card set` and `formation seat`.
- Each peer chief runs `formation card show 0-chief-<division> --room "$group"` (which supplies `record`, `crew`, `commands` and room lines), claims its record in one `orbit.task.update`, files its captains' (and advisors') assignments with `crew` and `orchestrator`, sends each `record` ID and `crew` to the opening chief, and waits for apply confirmation before `card set` or `formation seat`.
- As sole full-roster writer, the opening chief adds those IDs to `roster.json`, runs a second `formation roster apply --room "$group" --json < roster.json`, and confirms to the peer chief. Only then does the peer chief run `card set`, start its seats, and report who started (model, source) and what waits; the opening chief adds what carried over.
- On a host where a child cannot run a larger model than its parent, a chief cannot start a captain ordered on a larger model than its own. The admiral, or a chief on a large enough model, starts that captain, which still reports to its own chief.
