# Start the shift

1. Read the admiral’s unit/workspace pairs and named specialists, and establish context:
   - When the instruction file of the checkout the chief runs in names a Formation house file, read it after this skill (order: the admiral’s current words, then the house file, then this skill’s defaults; it grants no new authority).
   - Discover the actual owners and their registered crews with `orbit.workspace.list` and retain their host-qualified selectors.
   - Read the previous formation with `scribe group list` and `scribe group show <id>`, then the handoffs and Orbit records it names; for a still-open group use seat handoffs and report it, and with no group read the latest closed orchestration assignment per workspace.
2. Read `orbit.attention` with `limit: 1` for counts and degraded sources. Then read each requested workspace's seat with `orbit.resident.list`: the seat's state (live, between shifts, paused or stopped). Captains read the items.
   - A live shift: read it with `orbit.resident.show` for its checkpoint and deadline. It returns no warn notices: read those with `orbit.notice.list` with `workspace: "<ws_selector>"`, `kind: ["warn"]` and the default open status on the shift's owner (`hm_<owner>/ws_<name>`). Report an open warn from that response only.
   - An empty seat (no live shift): record its state and that it has no shift. Do not look for or invent a mandate, checkpoint or deadline; the same owner-scoped notice read still reports any open warn.
   - A workspace has a standing seat when the list reports one for it; where Orbit reports none, only a hand-opened resident can own attention.
   - **A standing seat that owns attention** takes a solo captain or no unit. Staff no attention-owning lineup, including one whose sergeant would receive the watch, and register no `attention` watch. The seat owns attention until the admiral has paused it and the live shift is paused, stopped or ended. It does not expire. An empty seat is held the same way; with no live shift, the admiral's pause alone ends the hold.
   - When the admiral asks for an attention-owning lineup on that seat, follow **An attention-owning lineup asked for while the seat owns attention** in [role-chief.md](role-chief.md#duties). Staff it only after that pause, as the temporary owner.
   - **A workspace without a seat** keeps the resident rule: hold any lineup that would register an `attention` watch until its resident is paused by the admiral or expired. If a resident starts during the shift, remove that watch before the resident takes attention back.
3. In the host-qualified coordination workspace (a house file records it), file each shift record with `crew` and `orchestrator` set together to the workspace’s registered crew matching the model that seat actually runs on (from step 1):
   - File the chief’s assignment via `orbit.task.add` with title `[orchestration]: formation <units> - <family>`, description, `acceptance_criteria`, complexity, tags `orchestration` and `formation-day`, and explicit `crew` and `orchestrator`; then claim the returned task ID in one `orbit.task.update` carrying `status: "in-progress"`, `plan`, `crew` and `orchestrator`.
   - File one proposed captain assignment per workspace via `orbit.task.add` titled `[orchestration]: <ws> - <family>` with description, `acceptance_criteria`, complexity, tags `orchestration` and `<ws>`, and explicit `crew` and `orchestrator`. Write the record ID and crew on the captain’s seat card; the captain claims it on its first turn in one `orbit.task.update` setting `status: "in-progress"`, `plan`, `crew` and `orchestrator` from the card.
   - If starting an advisor, file its proposed assignment via `orbit.task.add` titled `[advisor]: formation <group> - <family>` with description, `acceptance_criteria`, complexity, tag `advisor`, and explicit `crew` and `orchestrator`, and write the record ID and crew on its card; the advisor claims it on its first turn in one `orbit.task.update` setting `status: "in-progress"`, `plan`, `crew` and `orchestrator` from the card.
   - If no registered crew matches a seat’s model, tell the admiral once, leave the field as filed and note it on the record; never pick a near match.

   Use the installed `orchestration-session` and `orchestration-manager` procedures for those records.
4. Where Scribe is configured, open the shift group with the admiral’s actual typed line. Join once under the seat’s own name, author and rank. Carry its ID as the roster's room and in the seat cards. Group membership records member context under Scribe’s rules. Session capture is a separate admiral opt-in. If a quote or join is refused, report once and continue staffing. Retry opening on a valid typed turn. Repair the seat only when its recorded identity is established.

```sh
scribe group open --kind formation --project "$project" --title "$title" --related "task:$assignment" --quote "$typed_line"
scribe group join "$group" --as "$seat" --author "$model" --role "$rank"
```

   Every captain, plus any seat with a cross-provider edge or registering, receiving or reading watches (including `0-chief`, `0-aide` when relaying across providers, `0-advisor` and shared specialists), joins Formation mail once beside `scribe group join` so each seat gets its seat folder (`seat_dir`) and local mailbox. Same-provider seat messages keep native channels.

```sh
formation mail join --json
```

   Pass `"$seat" --room "$group" --json` if Scribe is unavailable. Read `seat_dir` from that JSON to save the seat card; a terminal shows a `Seat folder:` line instead.

   After `formation mail join --json` succeeds, run this route check in the assigned session. Include the join command and the check in each seat’s startup instructions.

```sh
env -u FORMATION_ROOM formation mail who
```

   - The check must list the assigned seat. Clearing `FORMATION_ROOM` makes `mail who` use the session route that the hook reads.
   - If the join or route check fails, report a startup failure and repair it before the seat takes work. A passing check after a failed join can reflect an earlier route.
   - For `seat_dir_unavailable` on a legacy seat folder, follow the mode `0700` correction and retry. For `session_route_unrestored`, repair the named session pointer and join again.

5. Before briefing any seat, write and apply one version 2 roster for the full lineup:
   - In `roster.json`, include each seat's `name`, `role`, `host` (`claude-desktop`,
     `codex-desktop`, `antigravity` or `headless`), `workspace`, `reports_to` parent, `model`, `effort` and
     `record` ID (`null` if it has no record), plus `routes` as `from`/`to` seat pairs (`[]` if none).
   - Apply it with `formation roster apply --room "$group" --json < roster.json`. This stores
     the roster in the room; a check alone does not apply it or grant authority.
   - Formation Rule 1 still applies: the roster grants no routes. Antigravity wake and notification limits are in [Antigravity mechanics](provider-antigravity.md).
   - If a seat or unit is added later, edit this file and apply the full roster again.
6. When the house file names a house catalog, load it now that the roster is applied with the primary command: `FORMATION_FORMAT=json formation house load --room "$group" < <house catalog>`. It also accepts version 1 grants files for compatibility; `formation grant load` remains a compatibility alias for version 1 and version 2 inputs.
   - The load replaces the room's house classes, subjects, grants and rules together, leaves day grants alone, and changes nothing when the catalog is already loaded.
   - A standing grant or rule changes only through that catalog, which the admiral approves as a diff.
   - A catalog cannot grant `grant` or `credentials`, change a built-in catalog class, name an unknown version, or carry a malformed rule or undeclared subject. A nonempty `remove_classes` list is refused whole, even one naming a house class: omit the class to withdraw it. A refusal is JSON on stderr; report its `code` and continue without the catalog.
   - House classes are not fixed: a class the catalog omits leaves the catalog on that load, and one it lists again takes its new definition, so its holder can change. Omission does not end a day grant: a day grant that names the class still covers it.
   - Check the load output for any `unstaffed_workspaces` and any `warnings` (a seat's rule list passing 32 rules or 8 KB).
7. Carry open requests from the previous formation into this room: `formation request carry --from <previous group id>`. It copies each open request with its id and history, skips settled ones, and maps a holder missing from the new roster to the chief. Then `formation request list --waiting admiral` gives the queue to report in step 10.
8. The chief runs `formation grant list` and records each active grant or withhold and the loaded rule count on the shift assignment, including each grant's class, effect, target, workspace, limit, `entered_by` and `source`.
   - `entered_by` says who entered it; `source` says where and when the admiral gave it.
   - For each seat, fill the card's `settles` line from `formation grant list --seat <seat>` and its `rules` line with `formation rule list --seat <seat>` and the count (not the rules). After grant-change mail, refresh the affected seat's list before briefing it.
9. Use the provider procedure. Fill one seat card (`assets/seat-card.md`) for the aide, each captain, any advisor and each named specialist with: `skill` path, `house rules` path (or `none`), `title` (`<seat>: <short role or scope>`), role file, unit, group/room, record ID and crew, workspace selector, repo and base branch, parent, allowed recipients, repair mode, attention ownership, effective `settles` list and `rules` command/count from step 8, handoff summary and open-item counts.
   - Select [Claude mechanics](provider-claude.md), [Codex mechanics](provider-codex.md) or [Antigravity mechanics](provider-antigravity.md) according to each seat's host.
   - Every seat, including `0-chief`, retitles its own visible chat to its `title` on its first turn using its host's provider procedure.
   - A captain owning its workspace’s attention registers `attention` (when Orbit is configured) and `ci` in the room watch set and starts `formation watch run` in the background; other captains join `formation watch run` as standbys through the shared room.
   - A captain in a resident-owned workspace registers no `attention` watch while the resident owns attention.
   - While a standing seat owns attention, its captain is solo and registers no `attention` watch. Write `standing seat <workspace>, shift <mandate id>` on the card's `attention` line, or `standing seat <workspace>, <seat state>, no shift` when the seat is empty.
   - After the admiral has paused the seat and the live shift is paused, stopped or ended, write `unit temporary owner (seat <workspace> paused, shift <mandate id> cannot act)` on the captain's card; for an empty seat, write `unit temporary owner (seat <workspace> paused, no shift)`. The captain copies it onto each card it fills, registers the single `attention` watch, and the sentry uses the same recipient and does not add a second one.
   - Keep the chief’s fallback probes unconfigured until the seat-network design settles their recipient (`0-aide` vs `0-chief`).
   - A captain fills seat cards for its own unit (carrying its card’s `house rules` path or `none` and its `attention` line), starting the sergeant before the sentry; a lieutenant starts only when ordered. Name any missing integration and what the seat can still do.
10. Record the room name (`$group`) on the chief’s assignment; keep the roster in the room, not in a record comment. Verify starting watch coverage with `formation watch list` (or `--json`), record each captain’s watches and reader state, and each seat workspace’s seat state and any live shift, on the chief’s assignment for close-out comparison, apply the provider’s reporting mode, and tell the admiral who started, what carried over (open requests included) and what awaits them.
