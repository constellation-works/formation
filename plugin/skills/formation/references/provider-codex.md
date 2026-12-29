# Codex

## Example models

Used only when neither the order nor the house file names a model.

| Rank | Model | Effort |
| --- | --- | --- |
| Colonel, captain, major | Sol or Astra | high |
| Lieutenant | Sol | medium |
| Sergeant | Terra | medium, or high for a hard repair |

## Start a seat

1. Run `group start` for the seat first, so Formation expects it.
2. If the start is manual, use a desktop chat. Create a new one only when the general asked for new chats, and otherwise use the one the general assigned. Its first message is `formation seat <seat> <group>`.
3. A child made with `spawn_agent` belongs to its parent and has no chat of its own. Use one for a seat only if the general agreed to a headless seat. Pass the model and effort yourself, with `fork_turns="none"` if the host needs it.
4. Check that the seat joined with `roster show <seat>`, and that it runs the right model.

## Title

A desktop seat renames its chat with the host's title tool, using the title from `roster show`. Without that tool, leave the title and say so once. A child has no title.

## Mail and waking

- A desktop seat stops working after it answers. Before you end a turn, check your assigned work and start the next task your orders allow. A lieutenant checks the [whole board](lieutenant.md#each-wake).
- Mail arrives with the next typed turn, and again when a turn ends if some is waiting.
- Formation can queue a wake for an idle desktop chat. The line it queues only tells you to read your mail. It approves nothing.
- A child that finishes, or messages an idle parent, does not start a turn for the parent. Do not count on it.
- Between chats on this machine, use the host's own chat messages if they are allowed. Inside one tree, use `send_message`, `wait_agent` and `followup_task`.
- `watch run` in a background shell mails its results and queues the wake. A background `watch wait` wakes nobody.

## Refresh and end

- Let the general's chat compact. If you cannot see your context use, keep your record current and work from it.
- Replace a worker only after the old one has stopped writing.
- At close, collect each child's results and end any wait. Archiving a desktop chat needs the general's word.

## Not available

No way to notify the general on their desktop has been proven. Put a blocking request in your next message in the general's chat.
