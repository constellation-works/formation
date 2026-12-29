# Continuity

A seat outlives the session that holds it. Use this when a session nears its context limit, restarts or is replaced.

## Before the limit

- At about 75% of context, or if you will pass it before your next check, bring your record up to date: current orders and owners, verified state, the next action, open request IDs and any watch reader you run.
- Keep the chat where the general talks to you. Let the host compact it.
- If Scribe is configured, write a handoff in continue mode and put its ID on your record. If the write is refused, put the handoff on the task.

## Coming back to the same seat

1. `formation roster show <seat> --group <group>` should name this session as the one that holds the seat.
2. Read your duty and rules again, then your record and handoff.
3. Compare the handoff with live tasks, claims and pull requests before you act on it.
4. Restart your watch reader if `watch list` shows none.

Do not claim your record again or run `scribe group join` yourself. In a linked group, an eligible named `formation mail join` can check membership. An ordinary same-session repeat returns `unchanged` without contacting Scribe when the host start is absent or planned, including a repeat after an unconfirmed result; `unchanged` itself does not confirm membership. Follow the [first-turn guidance](seat.md#first-turn) if membership is unconfirmed.

## Handing a seat to a new session

Replace a session only when it cannot continue or the general or its superior decides to. The seat, its record and its history stay the same.

1. The old session stops writing, pushes its work, ends its reader and updates its record.
2. The seat's own session, the colonel or the general runs:

   ```sh
   formation group start <group> --seat <seat> --replace --generation <n>
   ```

   `roster show --json` gives the generation. Read it just before you run this.
3. If the outcome is a pending manual start, open the new chat with `formation seat <seat> <group>` as its first message.
4. The new session takes its [first turn](seat.md#first-turn), reads the handoff and starts its own reader. The old session can no longer write or receive mail as that seat.

`start_in_flight` means another run is starting this seat. Wait for it, read the generation again and check that a replacement is still needed.
