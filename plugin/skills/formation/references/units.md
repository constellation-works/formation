# Units and ranks

Read [platoon command](platoon-command.md) for the version 2 battalion, company, platoon and squad hierarchy. Use the following lineups for legacy rooms.

| Order | Workspace seats | Who watches |
| --- | --- | --- |
| solo | Captain | The seat's live shift or an active resident, otherwise captain on its own wakes |
| duo | Captain, sentry | Sentry reports to captain |
| trio | Captain, sergeant, sentry | Sentry reports to sergeant |
| squad | Captain, lieutenant, sergeant, sentry | Sentry reports to sergeant. Lieutenant starts on its first heavy order |
| squad, repair mode off | Captain, lieutenant, sergeant | The sergeant receives the unit's watches and keeps its own wake ([running the shift](run.md)) |

`formation` alone staffs chief and aide. `formation squad orbit, solo scribe` requests two units. `formation add duo site` adds a workspace. An order with no division names reads as above. `formation trio scribe` resizes the existing unit. `formation add specialist standards` requests a standing adviser. `formation-complete` applies to the chief’s shift (with divisions, a non-opening chief’s division only) or, in a captain’s chat, that unit.

Read a model list after a unit as keyed by role: `duo scribe (captain <model>:<effort>, sergeant <model>:<effort>)`. A bare model list no longer selects ranks; a unit whose line-up departs from its definition says so in roles.

Names are lowercase letters, digits and hyphens, at most 24 characters. Use `0-chief` (or `0-chief-<division>`), `0-advisor-<n>` (counted from 1 room-wide), `0-aide`, `<ws>-0-capt`, `<ws>-1-lt`, `<ws>-1-sgt`, `<ws>-1-sentry` and `1-spec-<subject>`. A second lieutenant is `<ws>-1-lt2`. A house file records the coordination workspace and the aliases a long workspace name needs, each with its full workspace. Title a visible chat with the seat name followed by a short duty.

The admiral ranks above the chief. The admiral is a person, never a session: the one who gives the formation order and holds classes with no other current entry, including the two classes that can never be granted.

The chief keeps the roster and advises. While a unit has work running it wakes about every two hours and reads the pull requests merged since its last wake. A defect goes to that workspace's captain. A rule, design or role file that fell short goes to whoever writes the formation's designs.

The aide briefs the admiral, manages Scribe on instruction and relays quoted words. Optional advisors (`0-advisor-<n>`, each started on first need) advise the chief on design, standards and formation rules. Captains own assignments, and their main job is unblocking a stuck drain, run or pull request.

Lieutenants take one heavy order in their own worktree. Sergeants clear routine items. Sentries observe and report. A specialist answers only its asker. The provider reference sets the available staffing mechanism and gives the host’s example line-up.

A role names a duty, not a model: nothing refuses a seat, renames it or changes its rank because of its model. Each seat’s model and effort come from the first match: the admiral’s words in the order, then the house file’s line-up for that role, then the skill’s example line-up for that host. When the host cannot give the named model, report the gap before staffing the seat and substitute nothing.

A lineup that registers an `attention` watch does not share that ownership with a resident or with a standing seat that still owns attention. A solo can sit beside either and registers no `attention` watch.

The seat owns attention until the admiral has paused it and the live shift is paused, stopped or ended. Until then the workspace takes a solo captain or no unit, including when the asked lineup's sergeant would receive the watch. After that pause the authorized lineup is the temporary owner ([running the shift](run.md#standing-seats-and-attention-ownership)). The captain registers the single `attention` watch and the sentry does not add a second one.

For older records, lead, orchestrator, implementer, resolver and watcher mean chief, captain, lieutenant, sergeant and sentry respectively.

## Divisions

A division is a chief and the captains under it. Chiefs are peers; none reports to another and each reports to the admiral. Every chief has role `chief`. A shift whose direct reports fit one chief's span has one chief and no divisions, and nothing here applies to it.

- **The order.** `formation core: squad orbit, solo scribe; web: duo site, solo docs` names two divisions: `<division>:` then that division's `<unit> <workspace>` pairs, divisions separated by `;`. `formation add solo canon to core` adds a unit to one. A division name is at most eight lowercase letters or digits.
- **Names.** `0-chief` in a shift with no divisions; `0-chief-<division>` for a division's chief. Aide, captains and the seats under them, and specialists keep their names: a workspace is in one division, so a captain's name needs no division. Advisors are numbered once room-wide as `0-advisor-<n>` from 1 by the opening chief (with `reports_to` set to the requesting chief; single-chief shifts number from `0-advisor-1` the same way).
- **When.** The span is the house number, or eight direct reports (captains and advisors) where the house gives none. Passing it leads to a proposal to split, not a limit on advisors or chiefs. Eight captains and one advisor make nine, so the chief proposes a split whether the advisor is planned at the start or added mid-shift.
- **By what.** By subject: workspaces that send each other work, or that one ruling tends to bind together, share a division. A workspace is in exactly one division. Provider, host and unit size do not decide it.
- **Standing divisions.** The house file records them the way it records aliases: a name and its workspaces. Division names distinguish `0-chief-<division>` seats; house catalogs cannot grant authority to that rank.

| Who decides | What happens |
| --- | --- |
| The order names divisions | The opening chief staffs them as named |
| The order names none and the house file records standing divisions | It applies the house's |
| Neither, and the chief's direct reports exceed the span | It proposes a segmentation in its first reply and staffs on the admiral's answer |
| Mid-shift, a chief's direct reports pass the span | It says so once, with a proposed split. Adding a chief is the admiral's: `staffing` covers a rank inside a unit, not a chief |
