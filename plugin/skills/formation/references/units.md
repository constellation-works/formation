# Units and ranks

| Order | Workspace seats | Who watches |
| --- | --- | --- |
| solo | Captain | The seat's live shift or an active resident, otherwise captain on its own wakes |
| duo | Captain, sentry | Sentry reports to captain |
| trio | Captain, sergeant, sentry | Sentry reports to sergeant |
| squad | Captain, lieutenant, sergeant, sentry | Sentry reports to sergeant. Lieutenant starts on its first heavy order |
| squad, repair mode off | Captain, lieutenant, sergeant | The sergeant receives the unit's watches and keeps its own wake ([running the shift](run.md)) |

`formation` alone staffs chief and aide. `formation squad orbit, solo scribe` requests two units. `formation add duo site` adds a workspace. `formation trio scribe` resizes the existing unit. `formation add specialist standards` requests a standing adviser. `formation-complete` applies to the chief’s shift or, in a captain’s chat, that unit.

Read a model list after a unit as keyed by role: `duo scribe (captain <model>:<effort>, sergeant <model>:<effort>)`. A bare model list no longer selects ranks; a unit whose line-up departs from its definition says so in roles.

Names are lowercase letters, digits and hyphens, at most 24 characters. Use `0-chief`, `0-advisor-<n>` (counted from 1), `0-aide`, `<ws>-0-capt`, `<ws>-1-lt`, `<ws>-1-sgt`, `<ws>-1-sentry` and `1-spec-<subject>`. A second lieutenant is `<ws>-1-lt2`. A house file records the coordination workspace and the aliases a long workspace name needs, each with its full workspace. Title a visible chat with the seat name followed by a short duty.

The admiral ranks above the chief. The admiral is a person, never a session: the one who gives the formation order and holds classes with no other current entry, including the two classes that can never be granted.

The chief keeps the roster and advises. While a unit has work running it wakes about every two hours and reads the pull requests merged since its last wake. A defect goes to that workspace's captain. A rule, design or role file that fell short goes to whoever writes the formation's designs.

The aide briefs the admiral, manages Scribe on instruction and relays quoted words. Optional advisors (`0-advisor-<n>`, each started on first need) advise the chief on design, standards and formation rules. Captains own assignments, and their main job is unblocking a stuck drain, run or pull request.

Lieutenants take one heavy order in their own worktree. Sergeants clear routine items. Sentries observe and report. A specialist answers only its asker. The provider reference sets the available staffing mechanism and gives the host’s example line-up.

A role names a duty, not a model: nothing refuses a seat, renames it or changes its rank because of its model. Each seat’s model and effort come from the first match: the admiral’s words in the order, then the house file’s line-up for that role, then the skill’s example line-up for that host. When the host cannot give the named model, report the gap before staffing the seat and substitute nothing.

A lineup that registers an `attention` watch does not share that ownership with a resident or with a standing seat that still owns attention. A solo can sit beside either and registers no `attention` watch.

The seat owns attention until the admiral has paused it and the live shift is paused, stopped or ended. Until then the workspace takes a solo captain or no unit, including when the asked lineup's sergeant would receive the watch. After that pause the authorized lineup is the temporary owner ([running the shift](run.md#standing-seats-and-attention-ownership)). The captain registers the single `attention` watch and the sentry does not add a second one.

For older records, lead, orchestrator, implementer, resolver and watcher mean chief, captain, lieutenant, sergeant and sentry respectively.
