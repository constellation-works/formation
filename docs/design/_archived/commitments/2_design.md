---
title: Formation — Commitments design
owner: claude
created_date: 2026-12-16
updated_date: 2026-12-19
last_validated: 2026-12-16
status: Deprecated
feature: commitments
doc_role: design
type: design
summary: The commitment record, its commands, the rules that open a check and store its mail, evidence, recovery, transfer between chiefs and rooms, authority limits, stages and proof.
tags: [commitments]
paths: ["crates/formation-core/src/app/watch/**", "crates/formation-core/src/app/hook.rs", "crates/formation-core/src/app/request/**"]
related_features: [watch, shift-messaging, delegated-authority, seat-procedures, roster]
related_artifacts: []
---

# Formation — Commitments design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

**The design in one paragraph.** A commitment is a row in the room with a time on it: the next check. There is no separate timer. The room's watch reader and the holder's own hooks ask one question of the store, "which open commitments are due and have no mail waiting?", and store one envelope for each. Mail, hooks and wakes then work as they do today. The holder answers a check by recording what it found and when to look next, or by closing the commitment.

Statements about today's code were read at `79b7004`. Everything else is proposed.

## 1. The record

| Field | Meaning |
| --- | --- |
| `id` | `com-<room>-<random>`, the shape a request id has. It is kept for life, across rooms |
| `ask` | What the admiral asked, in the words the chief recorded. Never edited |
| `source` | Where and when he said it |
| `relayed_by` | The seat that passed it on, when he did not say it in the holder's own chat |
| `opened_by`, `opened_at` | The caller that recorded it. `admiral` when he ran the command from a terminal |
| `done_when` | One sentence: what must be seen to call it done |
| `holder` | The chief that answers for it |
| `delegate` | A rostered seat, or none |
| `records` | Pointers to tasks, pull requests, requests or pages. May be empty |
| `next_check` | A time. Required while the commitment is open |
| `deadline` | A time, or none |
| `state` | `open`, `closed` or `carried` |
| `outcome` | On a closed one: `done`, `cancelled` or `superseded` |

Beside the row is an append-only **log**: opened, corrected, delegated, evidence, reported, mailed, reviewed, passed, carried, closed. Each entry has its time and the seat or source it came from. A correction is a log entry that names its own source. `show` prints the first ask and then each correction in order, so a later wording never hides the original.

**One invariant carries the feature: an open commitment always has a next check.** Every command that leaves one open either sets that time or keeps one that is still ahead.

### Storage

The room's SQLite store gains two tables, `commitment` and `commitment_event`, and `messages` gains a `commitment_id` column beside its `request_id`. They are append-only schema steps, so an older room upgrades in place. Each command changes the row, the log and any mail in one write transaction, as requests do.

The row also holds what the open check needs: when it opened, why, how many mails it has had and the receipt of the last one. Whether that mail was delivered or acknowledged is read from the mail row and never copied.

## 2. Commands

```sh
formation commitment open --ask "<his words>" --source "<chat and time>" \
    --done-when "<what must be seen>" --check <when> \
    [--relay <seat>] [--delegate <seat>] [--record <pointer>]... [--deadline <when>] [--to <chief>]
formation commitment list [--holder <seat>] [--late] [--state open|closed|carried|all] [--all-rooms] [--json]
formation commitment show <commitment> [--full] [--json]
formation commitment review <commitment> --note "<what I found>" [--check <when>]
formation commitment update <commitment> --source "<chat and time>" \
    [--correction "<his words>"] [--done-when "<…>"] [--deadline <when>|none]
formation commitment update <commitment> [--delegate <seat>|none] [--record <pointer>]... [--check <when>]
formation commitment report <commitment> --note "<what I did>"
formation commitment pass <commitment> --to <chief> --note "<why>"
formation commitment close <commitment> --outcome done (--observed "<what I saw>" | --reported "<whose word, and what>")
formation commitment close <commitment> --outcome cancelled --source "<chat and time>"
formation commitment close <commitment> --outcome superseded --by <commitment>
formation commitment carry --from <room>
```

`<when>` is an RFC 3339 time or a length of time from now, such as `45m`, `4h` or `2d`. A check sooner than 5 minutes away is refused.

| Command | Who may run it | Effect |
| --- | --- | --- |
| `open` | A chief, or the admiral | Stores the commitment. The holder is the caller, or the chief `--to` names. When the caller is not the holder, the holder is mailed. `--source` may be left out from a terminal, where it is recorded as `terminal`. An open commitment with the same ask and source is refused as `commitment_exists`, with its id, so a retry makes no second one |
| `review` | The holder | Answers an open check, or records an early look. `--check` may be left out only while the present next check is still ahead |
| `update` | The holder, or the admiral | Corrects or adds. A change to what was asked, what proves it or the deadline needs `--source`, because those are the admiral's terms |
| `report` | The delegate | Records the delegate's claim as evidence (§4). It changes no state |
| `pass` | The holder, or the admiral | Gives it to another chief (§6) |
| `close` | The holder, or the admiral | Ends it. `cancelled` needs the admiral's word as `--source`. `superseded` needs an open commitment to point at |
| `carry` | The opening chief of both rooms, or the admiral | Copies open commitments from an earlier room (§6) |
| `list`, `show` | Any seat in the room, or the admiral | Reads. Writes nothing |

Naming a delegate sends it nothing. The chief gives the order by its usual route and includes the commitment's id.

### The list

```
ID       HOLDER   DELEGATE      NEXT CHECK  CHECK      LATE    DEADLINE  ASK
com-…c3  0-chief  docs-0-capt   13:05       stored     2 h     -         Rewrite the install page
com-…a1  0-chief  site-0-capt   14:30       delivered  40 min  18:00     Get the fix onto the live site
com-…b2  0-chief  -             16:00       scheduled  -       -         Find out when the audit starts
```

- **Order.** Late first, the longest wait on top, then by next check. Ids are shortened here to fit the page. The command prints them whole.
- **The `CHECK` column** shows how far the present check has got, by the table in [§3](#how-far-a-check-has-got).
- **`list` shows open commitments by default.** Its help says so, and a line on stderr says how many others there are.
- **`--all-rooms`** reads every room in the Formation home, for a promise left behind in a closed one. Only the admiral may use it.
- **`formation status`** gains one line: `commitments  7 open, 2 late`.

### Refusals

| Code | When |
| --- | --- |
| `chief_required` | The holder would not be a chief on the roster, or several chiefs exist and none is named |
| `not_holder` | The caller is not the holder. The message names the holder |
| `not_delegate` | `report` from a seat that is not the delegate |
| `commitment_exists` | The same ask from the same source is already open |
| `check_required` | The command would leave an open commitment with no check ahead |
| `commitment_closed` | Any change to a closed commitment |
| `commitment_carried` | Any change to one that moved on. The message names the room it is in now |

## 3. Checks and wakes

### When a check opens

| Cause | Condition |
| --- | --- |
| `due` | The next check has come |
| `deadline` | The deadline has come. Once per deadline |
| `evidence` | An evidence item is waiting that no mail has named yet |

Two things look for these conditions, with the same function:

1. **The watch reader,** on each pass, under its lease, for every holder. It passes once a second, and the test is one indexed read that writes nothing when nothing is due.
2. **The holder's own hooks.** The prompt and stop hooks look before they read mail. A Claude stop hook that is holding looks on each poll, so a chief inside its hold is woken on time even when the room has no reader.

In one write transaction the function confirms that the commitment is still open and due, stores one envelope to the holder and marks the check mailed. Two callers at once cannot both do it: the second finds it done.

### The rules that keep it quiet

- **At most one unread mail per commitment.** While a check's mail is undelivered, nothing more is stored for it. More evidence joins the log, and the next mail names it.
- **An unanswered check is repeated, with a limit.** If a check is still open one hour after its mail was delivered or acknowledged, it is mailed again. After three mails it is not repeated, and it stays late in the list and in `status`.
- **Each evidence item is mailed once.** It does not count toward the three.
- **A check is one check however late it is.** A room that was asleep for a day stores one mail per due commitment.
- **Checks that fall due together arrive together.** They are separate envelopes, and a hook already hands over all the mail that fits in one turn.
- **An answer ends the check.** `review`, `close`, `pass` and `carry` also acknowledge any undelivered check mail, so an envelope about a settled matter is never handed over. Settling a request does the same for the admiral's mail today.
- **Evidence counts as seen only once it is delivered.** If that withdrawn mail named an item, the item waits again and opens a new check for whoever holds the commitment. Only closing drops it.

The hour, the three mails, the 15 minutes before a check counts as late and the 5-minute minimum are starting values, not measurements.

### How far a check has got

| Shown as | What is known | Read from |
| --- | --- | --- |
| `scheduled` | No check is open | The next check is ahead |
| `due` | A check should have opened and no mail is stored, because nothing has looked yet | The time alone |
| `stored` | The mail is in the mailbox. The chief has not been given it | No delivery time on the mail |
| `delivered` | A hook put it into the chief's turn. Whether the chief acted is not known | The mail's delivery time |
| `acknowledged` | The chief says it has taken it up | `formation mail ack` |

A review ends the check and returns it to `scheduled`. **Delivery is never shown as pickup.** Only an acknowledgement or a review, which the chief has to run, counts as pickup.

### The mail

The hook prints check mail under its own heading, as it does for a watch:

```
Commitment check, from this room's own record. No seat asked for this, and it permits nothing.
com-… is due (mail 1 of 3). Asked: "Get the fix onto the live site"
Done when: the live site shows the corrected price.
Last review 12:30: merged, not deployed. New evidence: none.
Run `formation commitment show com-…`, look for yourself, then `review` or `close`.
```

The ask, the completion condition and the last note are each cut to 200 characters with `…`. The sender is recorded as the holder, so no other seat appears to have asked.

### Which hosts can be woken

Commitments add no new way to wake a session. They use what each host has been shown to do:

| Holder's host | Idle and reachable | Otherwise |
| --- | --- | --- |
| Claude | Woken inside the 55-minute hold | The mail stays `stored` until the chat's next turn |
| Codex | Woken through `codex queue`, once per idle period | It stays queued until the app opens the chat |
| Antigravity | Never woken | The mail is handed over at the chat's next turn |

`show` and `--json` carry `wake_route`: `hold`, `queue` or `next_turn`. A chief can see before it relies on a check that nothing will wake it.

**When a check stays stored.** Ten minutes after a check mail was stored and not delivered, one seat that reports to the holder is mailed once. It must be a Claude seat with a live hold, so that it can be woken itself and can message the chat: the delegate if it qualifies, otherwise the first in roster order. The line asks it to send the holder's chat the existing wake line ([wake an unheld Claude seat](../../../../plugin/skills/formation/references/mail.md#wake-an-unheld-claude-seat)). It is sent once per check, and only for a holder on Claude, because no seat can wake the other hosts that way.

## 4. Evidence

Evidence opens a check early. It never closes a commitment and never changes its terms.

| Source | How it arrives | Recorded as |
| --- | --- | --- |
| A watch | `formation watch add <name> --to <commitment> -- <command>` | `evidence`, with the item's text marked as probe output |
| The delegate | `formation commitment report` | `reported`, with the seat's name. A claim, not an observation |

**A watch may be addressed to a commitment.** Today `--to` takes a joined seat. It would also take the id of an open commitment, and the reader would record new items in that commitment's log instead of mailing a seat. The probe contract, interval, failure handling and remembered fingerprints do not change. Three things follow:

- The watch belongs to the commitment. A new holder needs no change to it.
- Closing the commitment removes its watches in the same transaction. A read still in flight is discarded, because the reader already checks that the watch exists before it commits a result.
- A failed read is recorded and mailed once, as today, and is labelled `read failed`. It is never shown as evidence of progress.

A probe written for a commitment prints an item only when the thing it waits for is true. One that also prints "still open" wakes the chief for nothing.

**Not a source: a request settling.** Its asker is already mailed. A chief waiting on a request names it with `--record` and reviews the commitment when that mail comes.

## 5. Recovery

| What fails | What happens |
| --- | --- |
| The reader dies | A standby takes the lease within 60 seconds, as today. With no standby, the holder's next hook finds the check |
| No reader at all | A hook tells the seats that depend on it. That notice today goes to seats with a watch. It would also go to a chief that holds an open commitment |
| Someone ran `watch stop` | Hooks still find due checks. The list shows any that nothing has looked at as `due` |
| The mail is stored and the wake fails | The mail waits. It shows as `stored` and then late, and a Claude chief gets the relay line above |
| The mail was delivered and the chief lost it, to a compaction or an ended turn | It is repeated after an hour |
| The chief's session is replaced | `mail join` already reports that a session was replaced. In that transaction, each check the old session was given and never answered is made ready to mail again at once, with its count reset |
| The computer sleeps or restarts | Times are absolute and stored. The next look finds whatever came due, once |
| A crash between storing the mail and waking the host | The mail is committed first. The next hook delivers it |
| An older binary opens an upgraded room | It is refused, as after any schema step today. Update every host's binary before the first shift that uses commitments |

Nothing on this list needs a job to be re-armed, because no job exists. The store is the schedule.

## 6. Transfer

A transfer changes the holder and nothing else. The id, the ask, its source, the corrections, the records, the next check, the deadline, the log and the watches stay as they were.

**The same seat, a new session.** Nothing to do. The holder is a seat name, and [§5](#5-recovery) covers a check in flight.

**To another chief, in one room.** `pass` sets the new holder, acknowledges the old holder's undelivered check mail and mails the new holder once, in one transaction. From then on the old holder's `review` is refused as `not_holder`. The new chief must have joined. If a check was open, it opens again for the new holder.

**To the next shift.** `carry --from <room>` follows `request carry`, with the same authority check in each room ([requests](../../delegated-authority/2_design.md#requests)).

- A holder that is still a chief on the new roster keeps the commitment. Otherwise it goes to the new room's opening chief.
- When the holder is not the caller, it gets one mail that says how many arrived. A check that came due between shifts opens at once.
- Its watches are copied with their remembered fingerprints, so nothing already seen is sent again, and are removed from the earlier room.
- The copy left in the earlier room becomes `carried` and names the new room. It is never due again and refuses every change.

Two rooms are two databases, so this step cannot be one transaction. The order makes a crash safe:

| Step | If it stops here |
| --- | --- |
| 1. Lock the earlier room for writing and read its open commitments | Nothing has changed |
| 2. Commit the copies in the new room | Both rooms hold them. A check may wake both chiefs until `carry` is run again. Nothing is lost |
| 3. Mark the earlier ones `carried` | Finished |

Running `carry` again skips every id the new room already has and finishes step 3. If the earlier copy changed after step 2, the command names it and leaves it open for the chief to reconcile. The earlier room is always locked before the new one, so two carries in the same direction cannot deadlock. Opposite directions at the same moment end in the store's lock timeout, and a retry succeeds.

**Between shifts.** A closed room opens no checks: no chief is there to answer. `roster close` succeeds, and its result names how many commitments are open. The first `roster apply` in a new room prints the other rooms that still hold some, with the count and the `carry` command. If nobody carries them, they stay readable through `list --all-rooms`.

## 7. Authority

- **A check grants nothing.** It says that it is time to look. Before any act that needs a grant, the chief runs `formation grant check`, as it would on any other turn. No command here reads, writes or implies a grant, and neither a commitment nor its source is accepted as the approval a request or a tracker asks for.
- **A relay stays a relay.** `--relay <seat>` marks words that reached the holder through another seat, and `show` prints "relayed by". Without it, the holder is recording what was said in its own chat. Formation cannot check either.
- **Outside records decide.** Formation prints a record's pointer and never fetches its state or stores a copy. When the tracker and a review disagree, the tracker is right about the task.
- **Names, not proof.** The holder check compares seat names, as requests do. It stops one seat from answering for another by mistake. It is not a barrier between sessions that share an account.
- **Text is data.** The ask, notes, reports and probe items are printed as data, and no command acts on their content.

## 8. The chief's work

1. **Open.** When the admiral asks for something that will not be finished in this turn, open a commitment before handing it on. A question answered in the same turn needs none.
2. **Choose the next check** by when an answer could exist, not by a habit of every two hours.
3. **Hand it on** with the id. Add a watch when a command can see the result.
4. **On a check, look at the source itself.** Then do one of four things:
   - step in, and `review` with what was done;
   - `review` with a new time;
   - `pass` it to the chief whose work it is;
   - `close` it.
5. **At each wake and at the end of a turn with the admiral,** report the late ones first, from `commitment list`. Anything that needs his decision is a request, named on the commitment with `--record`.
6. **At close,** leave open ones open. The next opening chief runs `carry` beside `request carry`.

## 9. Two examples

### No task anywhere

The admiral asks the chief to find out when the audit starts and tell him.

| Time | What happens |
| --- | --- |
| 10:00 | `open --ask "Find out when the audit starts and tell me" --done-when "The date is in his chat" --check 4h`. No delegate, no record. The chief sends the question |
| 14:00 | The check falls due. The chief looks and finds no reply. `review --note "No reply. Asked again" --check 2d` |
| 18:00 | The shift closes. The result says one commitment is open |
| Next day, 09:00 | The new chief runs `carry`. `show` gives the first ask, who said it and when, the note from 14:00 and the same next check |
| Two days after the review | The check wakes the new chief. The reply is there. It tells the admiral and closes: `--outcome done --observed "Told him in his chat at 14:10: the audit starts on the 12th"` |

### Merged is not live

The admiral asks for a wrong price to be fixed on the site. Done when the live page shows the right one.

| Time | What happens |
| --- | --- |
| 10:00 | Opened with a delegate, the pull request as a record, `--check 3h`, and a watch that prints an item once the pull request is merged |
| 11:20 | The watch prints `merged`. The check opens early and the chief is woken. It opens the live page, which still shows the old price. `review --note "Merged 11:20. Live page still wrong, deploy at 12:00" --check 1h` |
| 11:40 | The delegate runs `report --note "Done, merged"`. The log marks it as the seat's claim, and the check opens again. The chief has already seen the merge. It reviews and keeps the 12:20 check |
| 12:20 | The check falls due. The page is right. `close --outcome done --observed "Live page shows the corrected price at 12:22"` removes the watch |

Neither the merge nor the report closed anything, because the completion condition was the live page.

## 10. Who reads it, and how much

| Output | Reader, and why | Size |
| --- | --- | --- |
| Check mail | The holder, to decide whether to look now | At most about 900 characters. A shift with 15 commitments checked every two hours for ten hours makes 75 mails, about 68,000 characters or 17,000 tokens, plus a turn for each group that falls due together. Assumed numbers, not observed ones |
| `list` | The holder and the admiral, to see what is owed | One line per open commitment |
| `show` | The holder before acting, and a new holder to take over | The terms and the last 10 log entries. `--full` prints the rest |
| The log | Whoever asks later what happened | A few entries per check. Kept with the room |

The chief's two-hourly wake stays until a shift shows that checks cover what it was for.

## 11. Build

Each stage works without the next.

| Stage | Builds | Main files |
| --- | --- | --- |
| 1. The record | The tables, `open`, `list`, `show`, `review`, `update`, `close`, and the `status` line. A chief can keep its list and see what is late | A `commitment` app in `formation-core`, with its store, command and output files |
| 2. Timed checks | The due test in the reader and the hooks, check mail and its heading, repeats, the rejoin rule, the wider stopped-reader notice | `app/watch/reader.rs`, `app/hook.rs`, `app/procedure/gate.rs`, `repository/watch_reader.rs` |
| 3. Transfer | `pass`, `carry`, the count on `roster close` and the notice on `roster apply` | `app/roster/`, `app/commitment/` |
| 4. Evidence | `report`, and `watch add --to <commitment>` | `app/watch/set.rs`, `app/watch/poll.rs` |
| 5. The relay line | One notice when a Claude holder's check stays stored | `app/watch/reader.rs` |
| 6. Skill and a real shift | The chief, start, close-out, mail and watch references, usage, evaluation cases, then one shift across a close | `plugin/skills/formation/` |

Stages 1 to 3 are the smallest useful whole: a promise that is listed, is checked on time and survives the shift. Each stage updates [usage](../../../usage.md) for the commands it adds.

### Passed over

| Alternative | Why not |
| --- | --- |
| A scheduled wake in the chief's host, one per promise | It ends with the session, nobody else can list it, and it must be cancelled by hand when the promise closes or moves |
| One recurring wake that rereads everything | That is today's two-hour wake. Every wake costs a turn with nothing due, and an urgent item waits for the next one |
| A request with a timer | A request asks who decides, and settling ends it. A promise begins where the decision ends |
| A tracker task for each ask | Many asks are not work, and a tracker cannot wake a chief. It would also tie Formation to one tracker |
| Closing by itself when a probe passes | A probe can be wrong or too narrow. "Merged" read as "live" is the case this exists to catch |
| `reopen` | A promise that failed after it was closed is a new one, with its own source and check. Put the old id in `--record` |
| Priorities, labels and groups | No need has been observed. The list sorts by lateness |

## 12. Verification

Through the built executable unless the row says otherwise, in an isolated Formation home. Core tests set the time through the runtime's clock. Executable tests store past times, so none of them waits.

| Result | Check |
| --- | --- |
| A due check is mailed once | Two readers and a hook race over one due commitment. One envelope exists |
| It wakes on time with no reader | A Claude stop hold with no reader running. It returns the check when the time comes |
| The stages read true | One commitment through `due`, `stored`, `delivered` and `acknowledged`. A delivered one is never shown as picked up |
| It repeats, then stops | No answer across several hours of set time. Three mails, then none, and still late |
| A host that cannot be woken shows it | An Antigravity holder. `wake_route` is `next_turn`, the mail stays `stored`, the commitment becomes late, and its next turn receives it |
| A failed wake loses nothing | The fake Codex queue refuses. The next prompt hook delivers the mail |
| A day asleep makes one mail | The next check is a day old when the reader starts |
| A replaced session gets the check again | Deliver, rejoin the seat from another session. The new session is given it at once |
| No stale wake after closing, passing or carrying | Close with a mail stored and a probe in flight. Nothing is delivered and nothing new is stored. The same for `pass` and `carry`, where only the new holder is mailed |
| Evidence brings it forward, once | A watch item before the next check. One mail. The same item again makes none |
| Evidence is never lost to a review | One item lands after delivery, and another is in a mail that was never delivered when the review is recorded. The chief is mailed both |
| A transfer keeps everything | Carry with corrections, a future check, an unresolved note and a watch. `show` matches before and after, apart from the holder and the log's `carried` entry |
| A carry survives a crash | Stop it after step 2, and run it again. One open copy remains |
| The old chief cannot act | `review` from it is refused after `pass`, and in the earlier room after `carry` |
| A check changes no authority | The output of `grant list` and `grant check` is the same before and after a check, a report and a close |
| Both examples in §9 | Run end to end, with set times |
| A real shift | One due wake, one early wake by evidence, one check that was missed and recovered, and one carry between two chiefs. Counted from the log: mails per commitment, repeats, and checks answered late |

## 13. Concerns & Honest Limitations

- **The promise has to be recorded.** A chief that forgets to open a commitment is where it is today. Formation does not read chats and cannot notice.
- **A Claude chief idle for more than 55 minutes may not be woken on time.** The mail waits and shows as late. The relay line helps when another seat has a live hold. An unattended room waits for someone to type.
- **Nothing looks between shifts.** A promise due overnight is raised when the next shift carries it.
- **"Observed" is the chief's word.** The log shows who wrote it and when. It cannot show that the look happened.
- **Formation does not judge the completion condition.** A vague one lets a weak close through.
- **A probe runs in the reader's environment** and with its access, as every watch does.
- **The starting values may be wrong.** The first shift's counts decide them.
- **Not checked for this design:** how many open commitments a chief can follow, whether a chief in practice reviews each check or lets repeats run, and how the two-room step behaves under a real crash.

## Task References

No public issue or pull request is cited.
