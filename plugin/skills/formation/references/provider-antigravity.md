# Antigravity

An Antigravity conversation can hold a seat. It cannot be woken when idle, so it suits work that waits for its next turn.

## Start a seat

- No host adapter has been qualified for Antigravity, so `group start` leaves a pending manual start. Open the conversation and send `formation seat <seat> <group>` as its first message.
- If the skill is not loaded there, send `Run formation mail join <seat> --group <group>, then roster show <seat>, and take that seat.`
- Formation reads the conversation ID from `ANTIGRAVITY_CONVERSATION_ID`. Use `formation mail join <seat> --group <group>`. Omitting the seat is deprecated and warns. Discovery through Scribe has no live Antigravity trial.

## Session title

- On its first turn, an Antigravity seat retitles its own conversation to the title from `roster show` through `ConversationService/UpdateConversation` (Antigravity's `conversations` skill), passing the CSRF header over stdin with `-H @-` so the token stays out of process arguments:
  ```sh
  IFS= read -r title <<'TITLE'
  [<group>] <seat>: <scope>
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
- If the sandbox blocks localhost HTTP, rerun only that command outside the sandbox; if `ANTIGRAVITY_LS_ADDRESS`, `ANTIGRAVITY_CONVERSATION_ID` or `ANTIGRAVITY_CSRF_TOKEN` is unset, skip retitling and say so once.

## Hook delivery

`plugin/hooks.json` names one hook, `formation`, with two synchronous handlers. Each runs one `formation hook` command.

| Event | Command | What it does |
| --- | --- | --- |
| `PreInvocation` | `formation hook --provider antigravity --event user-prompt` | Adds unread mail to the turn as `injectSteps` with one `systemMessage`. Prints `{}` when no mail waits, including for an unjoined conversation. |
| `Stop` | `formation hook --provider antigravity --event stop` | With mail waiting, prints `decision` `continue` and the mail as `reason`. With none, prints `{}`. The check is immediate and holds nothing. |

Both handlers print `{}` and exit 0 when `formation` is not on PATH. Hook delivery records the handoff time, and the envelope stays in the inbox until `mail ack`. The hook's budget is 8,000 characters; read a larger envelope with `mail inbox`.

A delivered envelope is not replayed. Once a hook delivers it, the handoff time is recorded and later hooks skip it. Each `user-prompt` or `Stop` call delivers the queued mail in order, up to the 8,000-character budget, and stops before the next message that does not fit. If the first message does not fit, the envelope carries its header with a pointer to `mail inbox` instead.

When mail remains, the envelope ends with a count of messages still waiting. A second `Stop` with no new arrivals therefore delivers the next batch while a backlog remains, and prints `{}` once no undelivered mail is left and no watch notice is due.

Because Formation does not read Antigravity's `continuationActive` input, newly arriving mail or a remaining backlog can trigger back-to-back `Stop` continuations, and no live Antigravity run has exercised continuation chaining.

A background `formation mail inbox --wait 900 --group <group>` keeps an idle Antigravity seat `listening` (15s presence heartbeat) and returns unread mail without marking it `delivered` or waking the chat. It takes no reader, standby or hook-waiter lease, so it does not block `group close` by lease; stop it before closing if a busy mark remains, since its heartbeat keeps the 1-hour expiry open.

## Collaboration inside an Antigravity tree

Antigravity's subagent tools, `invoke_subagent` and `send_message`, carry work between conversations of one tree. Formation has not exercised them. Keep work inside the tree on those tools. Use Formation mail for an edge that crosses providers or reaches a seat outside the tree. Whether a subagent's hooks run under its own conversation id or its parent's is not known, so do not assume a subagent has a mailbox of its own.

## Not available

These capabilities are unavailable or unqualified for Antigravity. Do not claim them.

- **Idle wake.** Nothing outside the conversation starts a turn in an idle Antigravity conversation. The local `agy` binary has no `QueueMessage` method, and Formation's wake path queues only for an idle Codex binding. An idle seat reads its mail on its next turn. A running watch reader stores mail for the seat and does not wake it.
- **Blocking-request desktop notification.** No Antigravity notification has been qualified. Put a blocking request in your next message in the general's chat.

## Verified and unverified

| Mechanic | Status | Basis |
| --- | --- | --- |
| Hook output for both events, conversation binding and missing-id refusal | Verified by build tests | `cargo test -p formation --test hook_route antigravity` |
| Binding from `ANTIGRAVITY_CONVERSATION_ID` without `--as` | Verified by build test | `cargo test -p formation --test mail antigravity` |
| Plugin loader reads `plugin/hooks.json` with one hook and both events | Verified by the local `agy plugin validate --strict` | Validator output |
| Hooks fire in a live Antigravity conversation | Not run | Planned live trial |
| Empty-inbox second `Stop` prints `{}`; delivered mail is not replayed | Verified by build test, empty inbox only | `cargo test -p formation --test hook_route antigravity`: `antigravity_prompt_injects_mail_and_stop_continues_without_a_wake` delivers one envelope through `user-prompt`, then a second `user-prompt` prints `{}`. It delivers one more envelope through `Stop`, and a following `Stop` with nothing undelivered prints `{}`. |
| Second `Stop` delivers queued mail left by the first batch, without new arrivals | Code reading only; no build test | `render_batch` and `deliver_in_tx` in the hook app: the batch stops at the 8,000-character budget and only its receipts are marked delivered |
| Live Antigravity `Stop` continuation chaining on newly arriving mail or a remaining backlog | Not verified | Planned live trial (`continuationActive` is unread) |
| Unnamed join through Scribe | Deprecated, warns | No live trial. Use `formation mail join <seat> --group <group>` |
| Subagent hook identity | Not known | None |
| `invoke_subagent` and `send_message` with seat mail | Not exercised | None |
| Self-retitling via `ConversationService/UpdateConversation` | Verified in a live conversation | Returned updated `annotations.title` for `ANTIGRAVITY_CONVERSATION_ID` |
| Idle wake and blocking-request desktop notification | Not available | See Not available |
