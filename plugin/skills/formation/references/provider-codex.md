# Codex staffing and lifecycle

For a version 2 group, use [host pickup and title](platoon-command.md#host-pickup-and-title) and read the stored seat binding before confirming pickup. Legacy room joins below use the room workflow.

Keep the chief, aide and captains in the existing user-owned desktop chats the admiral assigned. A headless captain or aide is possible when the admiral requests one. A collaboration subagent is a child of its spawning session. Record which type each seat actually is. Creating a new sidebar chat requires the admiral’s explicit request for a new chat. A missing desktop seat stays unstaffed until bound or explicitly created.

Resolve each seat’s model and reasoning effort from the admiral’s order (keyed by role), then the house line-up, then the Codex example line-up below. Nothing refuses, renames or ranks a seat because of its model. If the host cannot give the named model or effort, or no model is resolved for the seat, report the gap before staffing the seat and substitute nothing.

### Codex example line-up

| Rank | Model | Reasoning effort |
|---|---|---|
| Chief | Sol or Astra | As configured in the chief’s chat |
| Aide | Sol | High |
| Captain | Sol | High |
| Lieutenant | Sol | Medium |
| Sergeant | Terra | Medium for routine work, high for a difficult repair |

The aide row lets a plain first-shift order staff its aide with no house file. An order or house line-up that names the aide still takes precedence over it.

For authorized headless work, resolve the model named for the seat to an available model ID and pass the model and effort explicitly to `spawn_agent`. Use `fork_turns="none"` when the host requires a fresh fork for overrides. This applies when the chief spawns a reinforcement on a captain’s behalf as well. If the requested model or effort is unavailable, or no model is named in the order, house line-up or example line-up, report the gap before staffing the seat and substitute nothing.

- On its first turn, every Codex desktop seat retitles its own chat to the `title` on its seat card (`<seat>: <short role or scope>`) using the host's chat-title tool (such as the local `codex-app-tools` MCP server) when exposed. A subagent or headless session with no sidebar chat skips this; a desktop seat whose host exposes no rename tool leaves the title untouched and notes it once to its parent or the admiral.
- Start with `spawn_agent`, giving each child a task name and the one-line seat message (`formation seat <seat> <room>`) as its first message (the seat prints its card with `formation card show <seat> --room <room>` to read its role, record, authority briefing, routes and reader). A fresh fork needs the seat line too.
- Save each child's collaboration path and confirm actual staffing from tool results. A subordinate reports with `send_message`; a parent can use `wait_agent` while its turn is active, or `followup_task` to give an idle child another order.
- Resolve desktop addresses from assigned chat IDs. Use an authorized same-host chat messaging tool if exposed, collaboration tools (`spawn_agent`, `send_message`, `wait_agent`, `followup_task`) inside a Codex tree, and Formation mail for cross-provider seats in the same local room.
- `UserPromptSubmit` adds unread mail at the start of a Codex turn. `Stop` checks for waiting mail and lets the turn end immediately when the inbox is clear.
- Formation can queue a wake for the current idle seat. The fixed line identifies itself as Formation input. Treat it as a signal to read the hook-delivered envelope and preserve the normal approval rules.
- If a wake cannot be queued, the envelope remains available at the next normal hook. The admiral can type directly in the captain's chat.
- A completed child or explicit child message has reached an idle Codex parent without starting another turn in the tested build. Require a new turn in that exact chat for a wake claim.
- For shared watches, join the room (`formation mail join`); an attention-owning Codex captain registers `attention` and `ci` via `formation watch add` and starts `formation watch run` in a background shell, while other captains join as standbys. The reader persists watch mail before queueing a wake (`codex queue`), and `UserPromptSubmit`/`Stop` deliver it on the next turn.
- Inspect reader/standby state and failures with `formation watch list [--json]` (`live`, `none`, `stopped`; `read failed` on probe error). If all readers end with the session or shell without `formation watch stop`, affected seats receive a one-time `watch: nothing has read...` hook notice; start `formation watch run` again. Use `formation watch check -- <command>` to dry-run a probe; a background `watch wait` does not wake an idle Codex parent on exit.
- Preserve user conversation through host compaction. If context usage or self-clear is unavailable, checkpoint on the record and continue from it. Replace a worker only after the old writer has stood down. For a desktop handoff, use the host’s supported user-authorized chat operation. Keep its visible chat distinct from any replacement child.
- At close, finish or hand back work and collect child evidence. End any
  remaining wait. Interrupt only a worker whose stop is authorized and whose
  running work is accounted for. Report which chats remain open. Desktop
  archiving requires the applicable admiral instruction and host support. A
  completed subagent has no sidebar chat to archive.
- On a full shift close, run `formation watch stop`, then remove each watch with
  `formation watch remove <name> --to <seat>` before `formation roster close`.
- On a single-unit close, pause or remove only that unit’s watches.

## Announce a blocking request

Announce a `--blocking` request that reaches the admiral once, with one line: `<request id> · <asker> · <the one-sentence ask>`. It carries no option text and no recommendation; those wait for the list. Do not announce a request that is not blocking, or one that waits on a seat.

Not available. No Codex host notification the chief may use has been exercised: the host tools in this reference are chat, collaboration and queue operations, and none notifies the admiral. The chief falls back to its next turn's list (`formation request list --waiting admiral`), where the request shows with its options and recommendation.

Write the mechanism here only after a chief's session sends the line once and the admiral confirms it reached him. Name the run that did it.
