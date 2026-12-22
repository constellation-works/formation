# Claude

For Claude Code sessions in the Claude desktop app. A headless or terminal session may lack the session tools, so look at what you have before you promise a seat.

## Example models

Used only when neither the order nor the house file names a model.

| Rank | Model | Effort |
| --- | --- | --- |
| Colonel, captain, major | Opus | high |
| Lieutenant | Opus | medium |
| Sergeant | Sonnet | medium |

A child session cannot run a larger model or a higher starting effort than the session that starts it. Check your own with `get_session`. If a seat needs more, ask the general to open that chat.

## Start a seat

1. Run `group start` for the seat first, so Formation expects it.
2. If the start is manual, call `start_session` with fresh context, the seat's model and effort, its repository as the folder, and `formation seat <seat> <group>` as the whole message. Seats share the checkout and make their own worktrees.
3. The app may allow a start only in a turn the general typed. If it refuses, propose the session or ask the general to open it.
4. Check that the seat joined with `roster show <seat>`, and that its model and effort are right with `get_session`.
5. Call `detach_session` on it. A linked session reports every turn end to you, which floods a colonel. It reports by mail instead.

## Title

Each seat calls `set_session_title` with the title from `roster show`. Without that tool, leave the title and say so once.

## Mail and waking

- Mail arrives with the next typed turn. After a turn ends, the hook waits 55 minutes and wakes the chat if mail comes.
- After that, mail waits. Another Claude session can wake the chat by sending it `Formation mail waiting`.
- A lieutenant that has ended its turn with nothing running leaves one background `sleep 3000` behind, to wake itself. Each time it returns, check `watch list`, read the hourly kinds in [watches](watches.md#what-the-probes-do-not-see) and start it again.
- `watch run` lives only as long as this session's background shell. `watch list` shows each result as `ok`, `partial` or `read failed`. See [how to read them](watches.md#read-the-results).

## Refresh and end

- See your context use with `get_usage`. Let the general's chat compact rather than clearing it.
- To start clean, write the handoff first. Then call `clear_session` on yourself as your last act, and have your superior send `formation seat <seat> <group>`. If the app refuses, leave it.
- At close, stop your reader and timers before a chat is archived. Report a chat the app will not archive.

## Not available

No way to notify the general on their desktop has been proven. Put a blocking request in your next message in the general's chat.
