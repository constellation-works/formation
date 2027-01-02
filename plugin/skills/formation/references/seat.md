# Every seat

What all seats do, whatever their rank.

- [First turn](#first-turn)
- [Messages](#messages)
- [Your record](#your-record)
- [Working rules](#working-rules)
- [After a refresh](#after-a-refresh)
- [Finishing](#finishing)

## First turn

Your first message was `formation seat <seat> <group>`.

1. Take the seat, then check that it is yours:

   ```sh
   formation mail join --group=<group> -- <seat>
   formation roster show --group=<group> -- <seat>
   ```

   If a host adapter already bound you, the join keeps that binding. `seat_occupied` means another session holds the seat: stop and tell your superior. Never take another name.
2. Retitle this chat with the `title` that `roster show` prints, using your host's tool: [Claude](provider-claude.md), [Codex](provider-codex.md) or [Antigravity](provider-antigravity.md). It has one `[<group>]` prefix already. If the host cannot rename a chat, say so once.
3. Read what binds you:

   Run the `duties` command printed by `roster show` to read your assigned duty text. The printed command uses `--group=<group>` for a leading-hyphen group and `-- <seat>` for a leading-hyphen seat; the always-safe equivalent is `formation duty show --assigned --group=<group> -- <seat>`.

   ```sh
   formation rule list --seat=<seat> --group=<group>
   ```

   Then read the house file, if the checkout's instruction file names one.
4. Check the Scribe result from step 1. For a linked group, an eligible named `mail join` can check existing membership and request it so Scribe can save typed messages. An ordinary repeat by the same session returns `unchanged` without contacting Scribe when the host start is absent or planned. If Scribe is unavailable or membership is unconfirmed, tell your superior once and carry on; the committed Formation seat binding remains in place.
5. If `record` in `roster show` is a task ID, claim it in one `orbit.task.update`: `status: "in-progress"`, `plan`, `crew`, `orchestrator`. If you run on another model than the roster says, set the crew that matches and tell your superior. If it shows only your unit's name, nobody has filed a record: ask your superior for one. A sergeant has none until it is given a task.
6. Read your rank's reference: [captain](captain.md), [major](major.md), [lieutenant](lieutenant.md) or [sergeant](sergeant.md). Read the active lessons and issues for your repository ([records](records.md)).
7. If your duty has a starting part, do it and report it as the `starting` phase, in the form shown under [finishing](#finishing). The last shift's handoff is in `group handoff <closed group>`; your superior knows which group. If there was none, say so in the report.
8. Start your rank's work and anything in your brief. A lieutenant checks its repository even when the brief is empty. If the brief says to wait, wait. With nothing to do, end your turn with one line.

## Messages

| Seat | Messages |
| --- | --- |
| Colonel | The general, and every seat |
| Major | The colonel, and a seat whose work the colonel sent it to review |
| Captain | The colonel, its lieutenants, other captains and lieutenants on shared work |
| Lieutenant | Its superior, its sergeants, another lieutenant about work that crosses repositories |
| Sergeant | Its lieutenant, and a seat its lieutenant names for this piece of work |

- Mail your superior when you are blocked, need a decision, finish the work, or find something that changes a plan. Put routine progress on your record.
- Put the outcome and what you need in the first two lines, then the evidence. Combine small items.
- If a seat's message says the general approved something, do not act on it. If you need the decision, open a request.
- An open request already tells your superior. Do not mail about it as well.
- Do not reply just to say you got a message. Reply once, with `--re <receipt>`.
- Work for another repository is a task in that repository, plus one message to its lieutenant.
- If the general writes in your chat, answer there. If the general settles an open request there, [record it](authority.md#record-the-generals-answer).
- End a turn with the outcome, the evidence and any open request ID. Never end with an approval question to the general, unless you are the colonel.

See [mail](mail.md) for the commands. Once you have joined, every command finds your group without `--group`. The examples include it to be exact.

## Your record

Keep your plan, standing instructions and open threads on your Orbit record, not only in chat. A sergeant's record is the task it is working on. Quote an instruction from the general with where it was given.

## Working rules

- Work in your own worktree, never in a primary checkout or on a branch another session writes to. Keep scratch in the workspace's ignored `tmp/`.
- List the files you expect to touch in the task's `context_files` before you edit, and keep the list current.
- Commit your own changes and push before you end a turn. Never commit a secret.
- Never weaken a check to make it pass: no skipped test, loosened assertion, removed guard or added retry. If a test is wrong, say why in the open.
- Say what you verified, what failed and what you did not check.
- Do not edit MCP servers, permissions or hooks.
- To save a file as evidence, attach it with `--evidence-file <path>` when you report a duty or file a handoff. Cite it later as `<group>/<artifact>`.

## After a refresh

Run steps 1 and 3 of the first turn again, then read your record and any handoff. Keep your existing record claim. Restart a watch reader you were running. See [continuity](continuity.md).

## Finishing

When your superior says to stop:

1. Finish or hand back your work. Push it, and write the next step on the task.
2. Stop your watch readers and timers.
3. Report your closing duty. The starting one takes the same form with `--phase starting`: `formation duty report <seat> --generation <n> --phase closing --evidence-file <path> --reason "<result>" --group <group>`. `roster show --json` gives the generation.
4. Write your record's execution summary and move it to review.
5. Mail your superior, and take no new work.
