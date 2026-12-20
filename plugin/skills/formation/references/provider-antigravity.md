# Antigravity mechanics

For a version 2 group, use [host pickup and title](platoon-command.md#host-pickup-and-title). If Antigravity lacks a qualified start adapter, keep the pending action visible for the target session and verify pickup before exposing routes. The first-message and rejoin examples below are for legacy rooms.

Antigravity is a supported roster host with the wire value `antigravity`. Include it in a seat's `host` when staffing an Antigravity conversation. A roster describes seats and proposed routes; it grants no communication route or wake capability. Idle wake and blocking-request desktop notifications are unavailable until qualified on the receiving Antigravity host.

## First message

- Give any started Antigravity seat the one-line seat message `formation seat <seat> <room>` as its first message; the skill directs the seat to run `formation card show <seat> --room <room>` and take its output as the seat card.
- If the skill is not loaded in that session yet, send `"Run formation card show <seat> --room <room> and take that seat."` instead; the printed card's `skill` line gives it the path to read.

## Join seat mail

- The conversation id comes from `ANTIGRAVITY_CONVERSATION_ID`, which Formation reads when the Claude and Codex ids are unset. The hook reads the same id from the event's `conversationId`.
- Join by seat and room: `formation mail join <seat> --room <room>`. Build tests bind a conversation from its environment without `--as`. Check the route afterwards with `env -u FORMATION_ROOM formation mail who`.
- An unnamed `formation mail join` looks up open Scribe groups for the conversation. That lookup is not verified for Antigravity, because its test uses a Claude session id. If Scribe is unavailable or the seat is ambiguous, use the explicit form.
- Joining a seat that another session holds takes it over and reports `rebound: true`.

## Session title

- On its first turn, an Antigravity seat retitles its own conversation to the `title` on its seat card (`<seat>: <short role or scope>`) through `ConversationService/UpdateConversation` (Antigravity's `conversations` skill), passing the CSRF header over stdin with `-H @-` so the token stays out of process arguments:
  ```sh
  IFS= read -r title <<'TITLE'
  <seat>: <short role or scope>
  TITLE
  body=$(jq -cn --arg title "$title" \
    '{conversationId: env.ANTIGRAVITY_CONVERSATION_ID, annotations: {title: $title}}')
  curl -sS -X POST \
    "http://$ANTIGRAVITY_LS_ADDRESS/product.v1.ConversationService/UpdateConversation" \
    -H "Content-Type: application/json" \
    -H "Connect-Protocol-Version: 1" \
    -H @- \
    -d "$body" <<EOF
  x-antigravity-csrf-token: $ANTIGRAVITY_CSRF_TOKEN
  EOF
  ```
- Put the title alone on the line between the `TITLE` markers; quotes, `$` and backticks in it stay literal, and `jq` builds the request body.
- If the sandbox blocks localhost HTTP, rerun only that command outside the sandbox; if `ANTIGRAVITY_LS_ADDRESS`, `ANTIGRAVITY_CONVERSATION_ID` or `ANTIGRAVITY_CSRF_TOKEN` is unset, skip retitling and note it once to your parent or the admiral.

## Hook delivery

`plugin/hooks.json` names one hook, `formation`, with two synchronous handlers. Each runs one `formation hook` command.

| Event | Command | What it does |
| --- | --- | --- |
| `PreInvocation` | `formation hook --provider antigravity --event user-prompt` | Adds unread mail to the turn as `injectSteps` with one `systemMessage`. Prints `{}` when no mail waits, including for an unjoined conversation. |
| `Stop` | `formation hook --provider antigravity --event stop` | With mail waiting, prints `decision` `continue` and the mail as `reason`. With none, prints `{}`. The check is immediate and holds nothing. |

Both handlers print `{}` and exit 0 when `formation` is not on PATH. Hook delivery records the handoff time, and the envelope stays in the inbox until `formation mail ack`. The hook's budget is 8,000 characters; read a larger envelope with `formation mail inbox`.

A Stop that continues the turn can run again on the same mail. Formation does not read Antigravity's `continuationActive` input, and no run has ruled out a loop. The planned live trial in the shift-messaging scope records it.

## Collaboration inside an Antigravity tree

Antigravity's subagent tools, `invoke_subagent` and `send_message`, carry work between conversations of one tree. Formation has not exercised them. Keep work inside the tree on those tools. Use `formation mail` for an edge that crosses providers or reaches a seat outside the tree. Whether a subagent's hooks run under its own conversation id or its parent's is not known, so do not assume a subagent has a mailbox of its own.

## Not available

These capabilities are unavailable or unqualified for Antigravity. Do not claim them.

- **Idle wake.** Nothing outside the conversation starts a turn in an idle Antigravity conversation. The local `agy` binary has no `QueueMessage` method, and Formation's wake path queues only for an idle Codex binding. An idle seat reads its mail on its next turn. A running `formation watch run` stores mail for the seat and does not wake it.
- **Blocking-request desktop notification.** No Antigravity notification has been qualified. The chief falls back to the next turn's list, `formation request list --waiting admiral`.

## Verified and unverified

| Mechanic | Status | Basis |
| --- | --- | --- |
| Hook output for both events, conversation binding and missing-id refusal | Verified by build tests | `cargo test -p formation --test hook antigravity` |
| Binding from `ANTIGRAVITY_CONVERSATION_ID` without `--as` | Verified by build test | `cargo test -p formation --test mail antigravity` |
| Plugin loader reads `plugin/hooks.json` with one hook and both events | Verified by the local `agy plugin validate --strict` | Validator output |
| Hooks fire in a live Antigravity conversation | Not run | Planned live trial |
| Continuation does not loop on the same mail | Not verified | Planned live trial |
| Unnamed join through Scribe | Not verified | None |
| Subagent hook identity | Not known | None |
| `invoke_subagent` and `send_message` with seat mail | Not exercised | None |
| Roster host `antigravity` | Supported | `Host::Antigravity` in `crates/formation-store/src/contract/roster.rs` |
| Self-retitling via `ConversationService/UpdateConversation` | Verified in a live conversation | Returned updated `annotations.title` for `ANTIGRAVITY_CONVERSATION_ID` |
| Idle wake and blocking-request desktop notification | Not available | See Not available |
