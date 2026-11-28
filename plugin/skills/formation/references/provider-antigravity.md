# Antigravity mechanics

Antigravity is not a roster host. A roster `host` admits only `claude-desktop`, `codex-desktop` and `headless`, and the decoder rejects any other value, so the roster cannot staff an Antigravity seat. This reference covers one case: an Antigravity conversation that someone tracks by hand and joins to a room to exchange seat mail with rostered Claude and Codex seats. It does not make Antigravity a supported host, and it grants no wake and no route.

## Join seat mail

- The conversation id comes from `ANTIGRAVITY_CONVERSATION_ID`, which Formation reads when the Claude and Codex ids are unset. The hook reads the same id from the event's `conversationId`.
- Join by seat and room: `formation mail join <seat> --room <room>`. Build tests bind a conversation from its environment without `--as`. Check the route afterwards with `env -u FORMATION_ROOM formation mail who`.
- An unnamed `formation mail join` looks up open Scribe groups for the conversation. That lookup is not verified for Antigravity, because its test uses a Claude session id. If Scribe is unavailable or the seat is ambiguous, use the explicit form.
- Joining a seat that another session holds takes it over and reports `rebound: true`.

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
- **Blocking-request notification.** No Antigravity notification has been run. The chief falls back to the next turn's list, `formation request list --waiting admiral`.
- **Roster host.** An Antigravity `host` changes the roster contract and its consumers. That needs its own task and host qualification.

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
| Idle wake, blocking notification, roster host | Not available | See Not available |
