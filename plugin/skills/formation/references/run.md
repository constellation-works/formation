# Run and resize a formation

- Add a unit by running startup for that workspace, updating the roster and telling the aide. To resize, quote the admiral’s direction on the existing captain’s record. Keep that captain and assignment. File cards with `formation card set` and send the seat line (`formation seat <seat> <room>`) only for the added seats, update existing cards' `unit` or `attention` lines when they change, and wind down the removed seats. Record the new attention owner.
- Routine clearing goes to the sergeant. Order the lieutenant for heavy triage, root cause, implementation, PR rescue and review. Give one task, result and deadline at a time. Keep one writer per file set and record context files. Use persistent worktrees. A scratchpad holds disposable cursors, logs and inputs. In Constellation use the umbrella’s worktrees directory and its ignored tmp directory for host scratch.
- Repair mode says who repairs a red check or a merge conflict on an open PR. It is off only while an Orbit drain started with `--auto-fix` runs in the workspace: that drain repairs the PRs its runs published, and the unit records the failing test on the task. In every other case, including a workspace Orbit does not run, it is on: the CI reader lists the PR, the sergeant resolves it and the captain lands it.
- A squad staffed while repair mode is off has no sentry. The sergeant receives the unit’s `attention` and `ci` watches, and the `ci` watch reads the base branch only (`ci-read.sh --base-only`), because the drain repairs the pull requests. When repair mode turns on, replace the `ci` watch without the flag.
- That sergeant clears what its row allows and passes the captain what it cannot solve. It keeps the mute list, reads the digest kinds itself about once an hour, and keeps the wake its provider reference describes so that watch mail still reaches it when idle.
- The drain’s `--auto-fix` flag switches repair mode and the admiral’s word overrides it. The captain records the mode on its assignment and tells the sergeant when it changes. The sergeant role file holds the routes and the point at which it reports being overwhelmed.
- Keep an Orbit-published candidate on its accepted head. With repair mode on, repair it only through Orbit: a refresh for a head behind its base, a source repair for the candidate’s own failure or a conflict. In a squad, claim mechanical base-CI fixes immediately and send the PR to the captain. A failure needing diagnosis or a change to an assertion or guard goes to the lieutenant. A lieutenant never reviews its own work.
- Ask for one reinforcement by rank and reason. The chief can authorize up to a squad plus one extra lieutenant per workspace under the standing staffing mandate. Beyond that, ask the admiral. Record the new seat, routes, model and reader. Apply the provider’s actual capacity and launch constraints.
- Short fan-out is a bounded subagent assignment where authorized. Only the admiral adds a standing specialist. It earns a seat when multiple units repeatedly need the same subject. The chief and captains may ask it, and a lieutenant only when given its ID for an order. Send one question, source record, needed answer and fallback at next wake. The specialist replies to that asker with evidence. It may record a lasting answer on the named task.
- The room’s shared reader (`formation watch run`) runs all `on` watches and mails findings on change; any joined seat can manage ad hoc watches while it runs (changes apply on the next pass, within 10s, without restart), except that only a seat holding the chief's rank in the applied roster may add or replace a watch for the admiral.
- Test a probe without altering the room with `formation watch check -- <command>`. Add or replace a watch with `formation watch add <name> [--to <seat>] [--every <seconds>] -- <command>` (default 120s, min 10s; `--to` defaults to caller; replaces matching `(to, name)` keeping remembered fingerprints).
- A watch for the admiral (`--to admiral`, including a replacement) needs the chief's rank in the applied roster: without one it is refused with `no_roster`, and with one applied any other joined seat is refused with `admiral_via_chief` — open a request for the chief with `formation request open` instead.
- Inspect reader, standby and per-watch state with `formation watch list [--json]`. Pause or resume with `formation watch pause|resume <name> [--to <seat>]`, and drop with `formation watch remove <name> [--to <seat>]` (forgets fingerprints); the admiral's terminal removes a watch addressed to him with an explicit `--to admiral`.
- For sentry `rest` and `watch` orders, pause or resume the unit’s watches (`formation watch pause|resume ...`) rather than killing the shared reader; without a sentry, the captain or sergeant pauses/resumes them directly. The sentry still handles `mute` lines and the hourly digest (see **Role: sentry**).
- When transferring attention to a resident, pause or remove the unit's `attention` watch.
- A reader renews its lease every 15s and a standby takes over after 45s. Probes run in the active reader’s environment and saved `cwd`; failures show `read failed` in `watch list` and mail once until a clean read recovers.
- If all readers stop without `formation watch stop`, affected seats receive one `watch: nothing has read...` notice at their next hook event; run `formation watch list` and start `formation watch run` in a live seat’s background shell. Keep the chief’s fallback probes conditional until the seat-network design settles their recipient.
- A solo captain with open work can sit idle. In a duo, a review may wait for the hourly digest. If the host provides an authorized check, inspect outstanding records and request a status once from an idle owner. Avoid duplicate watches. Outcome, evidence and ask belong in the opening 400 characters of a report.

## Standing seats and attention ownership

- Keep one attention owner per workspace; a solo captain may sit beside a resident or a seat without registering an `attention` watch.
  - **Workspace without a standing seat:** hold any lineup that would register an `attention` watch until its resident is paused by the admiral or expired, including a sentry unit and any lineup whose sergeant would receive the watch (a duo staffing a sergeant, or a squad with repair mode off).
  - **Workspace with a standing seat that owns attention:** staff a solo captain or no unit, and no attention-owning lineup or `attention` watch. The seat owns attention until the admiral pauses it and its live shift is paused, stopped or ended; it does not expire. Read the seat and any live shift at start and each wake. An empty seat is held the same way until the admiral pauses it.
  - **An attention-owning lineup asked for while the seat owns attention** (a duo, trio or squad, including a sergeant who would receive the watch): staff none of it. Tell the admiral once, with one recommendation, and offer two ways:
    - solo coverage now (the seat keeps attention and the captain works none of its items); or
    - the admiral pauses the seat (`orbit resident control pause` on the seat; pausing is the admiral's, never the chief's) and the chief then staffs the lineup.
  - Staff that lineup only once the admiral has paused the seat and its live shift is paused, stopped or ended. File `attention: unit temporary owner (seat <workspace> paused, shift <mandate id> cannot act)` on the captain's card with `formation card set`. The captain registers the single `attention` watch (to self in a captain-and-sentry duo, otherwise to the sergeant); a sentry registers that same watch only when the captain has not, to the same recipient, and never adds a second.
  - With no live shift (an empty seat), file `attention: unit temporary owner (seat <workspace> paused, no shift)` on the captain's card with `formation card set` instead; the rest of this rule is unchanged.
  - **Planned handback:** while the seat stays paused, order the captain to stop the unit's attention work, including its watch recipient and sentry, and to acknowledge once all have stopped. Pause or remove the unit's `attention` watch for its recipient and verify with `formation watch list` that it is off or absent. Ignore queued or in-flight attention mail.
  - Record the acknowledgement and watch check on your assignment. Only after both, tell the admiral the unit is down and the seat can resume; the admiral alone controls the seat. If either is missing, hold the handback and tell him not to resume. Once he resumes it, rewrite every card's `attention` line to the standing seat with one `formation card set` per seat.
  - **Unexpected early resume or shift opening:** immediately order the unit to stop handling attention and pause or remove its `attention` watch, without waiting for the handback. Verify the stand-down and watch state, record the possible overlap and its known interval on your assignment, and inform the admiral. Ignore queued or in-flight attention mail. The admiral alone decides further seat action.

## Advisors and design rounds

Select only advisors in `formation roster show` whose `reports_to` is your seat. To add one mid-shift, request an opening-chief reservation (`0-advisor-<n>` from 1 room-wide) and wait for `roster apply`, or ask another chief to route to its own.

| The ask | Goes to |
| --- | --- |
| A follow-up on an advisor's prior answer or draft | That advisor. Its record holds the thread |
| A new ask | An advisor that answered all asks sent to it, or else the one with the fewest open asks |
| A second reading of a draft design | An advisor other than its writer |
| A design the admiral wants several drafts of | A round (below) |

A subject that several units keep asking about is a specialist's. An advisor is not tied to a subject.

### Round

A round gives one design task to two or more advisors, each writing alone. Read every draft in full, choose one and fold in the best of the others; the admiral approves or sends that document back. Only the admiral orders a round; never start one unasked, as it costs the design once per advisor. Order each advisor in one line: the task, `round` and its letter.

| Step | Rule |
| --- | --- |
| The brief | The task's description and acceptance criteria are the whole brief. The order adds a letter and nothing else |
| A later addition | Goes to every advisor in the round at once, in the same words |
| Where each writes | Its own worktree and its own branch, `design/<task>-<letter>`, as a draft pull request whose title and body name no seat and no model |
| What each may read | The task, the code and its own earlier work. Not another letter's branch, worktree or pull request, and not comments on the task about the round |
| Where it reports | The pull request number comes to you by message. Nothing about the design is written on the task until you have picked a document |
| When you compare | Once every letter answers the same questions. If an addition reached one letter late, wait for it |
| What the admiral sees | One request of class `design` with two options: approve the document you chose, or send it back. Say in it if you run on the same model as any writer in the round |
| After the pick | The approved document goes to that repository's captain to land. Close each other draft with one line naming what you folded in. Advisors may then read each other's drafts |

Nothing locks a round's independence: every seat runs as one user and can read every worktree. A commit trailer and a design doc's `owner` line name the model family, so a round across models is not blind to anyone reading the commits.
