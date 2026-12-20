# Claude staffing and lifecycle

For a version 2 group, use [host pickup and title](platoon-command.md#host-pickup-and-title) and read the stored seat binding before confirming pickup. Legacy room joins below use the room workflow.

Use this procedure in a Claude Desktop Code chat that exposes the session tools. In a headless or CLI session inspect the available tools. A plugin install alone does not provide desktop session management.

Resolve each seat’s model and effort from the order (keyed by role), then the house line-up, then the example line-up below. Nothing refuses, renames or ranks a seat because of its model. If the host cannot give the named model, report the gap before staffing the seat and substitute nothing.

| Rank | Claude example line-up |
| --- | --- |
| Chief | Current Fable or Opus, high effort |
| Aide | Haiku, high |
| Captain | Opus, high |
| Lieutenant | Opus, medium |
| Sergeant or specialist | Sonnet, medium |
| Sentry | Haiku, medium |

Check `get_session` on self before staffing. A child cannot exceed its parent’s model or starting effort. Ask for the required parent capacity if unavailable (or have the admiral start that seat when the host allows). Confirm the child’s effective settings. Where supported, `set_session_effort` changes effort for its next turn.

On a requested formation in Constellation, turn off the Claude Docs connector for formation sessions before spawning if the app offers `set_session_connector_enabled`. Inherit the permission mode. Use `start_session` with fresh context, name, model, effort and the one-line seat message (`formation seat <seat> <room>`), on the admiral’s own initiating turn. Shared-checkout seats use no worktree.

On its first turn, every Claude Desktop Code seat (including `0-chief` and any seat started in an existing chat or through `start_session`) calls `set_session_title` with the `title` on its seat card (`<seat>: <short role or scope>`). If the host exposes no `set_session_title` tool (such as a headless CLI session), leave the title untouched and note it once to your parent or the admiral.

Implementation lieutenants use their own persistent worktrees. A peer-initiated turn may require proposing the start for the admiral or waiting for their typed turn.

Send the roster before `detach_session`. Detach the aide, captains, advisor, specialists, sergeants and sentries after sending their seat line (`formation seat <seat> <room>`). Keep a lieutenant attached to its captain for turn-end results. Use native session messages by roster ID for same-host routes; an idle, detached Claude session starts a turn on a native peer message.

For shared watches and cross-provider routes, join Formation mail once (`formation mail join`). `UserPromptSubmit` adds unread mail to a typed turn, and `Stop` uses `asyncRewake` (3300s hold, 3600s host timeout, one live waiter per seat) to wake the session if mail arrives while waiting. After the hold expires, mail waits for the next hook or [manual wake](mail.md#wake-an-unheld-claude-seat).

A sergeant that receives watch mail with no sentry keeps one background `sleep 3000` running and starts the next when it returns. Each return starts a turn, and the turn's end renews the hold before it lapses. On that turn it checks `formation watch list`, reads the digest kinds and sends its held asks.

Each attention-owning captain registers `attention` and `ci` with `formation watch add` and starts `formation watch run` in a background shell; extra captains join as standbys. Only one reader holds the 45s lease (15s heartbeat); `formation watch list [--json]` shows the active reader, standbys (`reader.state`: `live`, `none` or `stopped`), and per-watch `last_result` (`ok, ...` or `read failed`).

A background `formation watch run` process lives only as long as that session’s background shell survives. If every reader exits without `formation watch stop`, the next hook delivers a one-time `watch: nothing has read...` notice to affected seats; restart `formation watch run` in a live seat’s background shell. Keep `formation watch wait` only for a standalone blocking wait (confirm background exit notification before relying on it).

Inspect context with `get_usage` if available. The chief and any captain in active admiral conversation compact. For a run-output-heavy session with a confirmed handoff, `clear_session` with self is its last act. The parent sends the restart line identifying the handoff (and the seat prints its card again with `formation card show <seat>`). Verify `formation watch list` and re-arm a reader if `none`, then re-establish the group seat before proceeding.

If the app refuses the clear because of live work, queued input, pinning or permissions, honor that refusal. The admiral can type /clear or /scribe continue with the handoff ID where applicable.

Before archiving a replaced captain, have it detach lieutenants it started.

At authorized shift close, capture the watch list, issue `formation watch stop`,
then remove each captured watch with `formation watch remove <name> --to <seat>`
before `formation roster close`. Do this before archiving roster sessions so
readers exit cleanly.

Read session records and leave the aide to the admiral. If pinned, on screen or
busy, report the session. A visible chief or captain can ask the admiral to
archive it when self-archive is refused.

## Announce a blocking request

Announce a `--blocking` request that reaches the admiral once, with one line: `<request id> · <asker> · <the one-sentence ask>`. It carries no option text and no recommendation; those wait for the list. Do not announce a request that is not blocking, or one that waits on a seat.

Not available. A Claude host may expose a `PushNotification` tool, but no run has exercised it from a chief's Claude Desktop Code session, so it is not a capability the chief may use. Do not send the line through it, through a seat's mail or through the admiral's own chat on a guess. The chief falls back to its next turn's list (`formation request list --waiting admiral`), where the request shows with its options and recommendation.

Write the mechanism here only after a chief's session sends the line once and the admiral confirms it reached him. Name the run that did it.
