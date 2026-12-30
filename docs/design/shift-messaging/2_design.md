---
title: Formation — Shift messaging design
owner: codex
created_date: 2026-11-29
updated_date: 2026-12-30
last_validated: 2026-11-27
status: Draft
feature: shift-messaging
doc_role: design
summary: Seat addressing, host delivery, shared watch mail and evidence from desktop trials.
---

# Formation — Shift messaging design

Today Formation addresses mail by group and seat. In the unbuilt [standing-groups design](../standing-groups/2_design.md), mail would belong to a shift. Reloading the group definition would notify each seat in that shift whose duties, rules or rights changed.

[Overview](1_overview.md) · [Decisions](4_decisions.md)

## Shape

| Part | What it is |
| --- | --- |
| Mailbox | One for each seat that needs it, in one group for each shift. Mail waits for a reader who is away |
| Address | The seat's name in its group. Where Scribe is used, both use the same group ID |
| Delivery | Host hooks hand unread mail to the bound session. Claude waits in the background. Formation queues a wake for a qualified idle Codex seat. Antigravity hands mail over at its next turn and has no idle wake or blocking-request desktop notification |
| Watch | One command that blocks on any number of probes (CI, pull requests, attention) and mails what is new to a seat |

### Built today

An offline roster checker, a leased watch reader, and a local SQLite inbox with session-bound seats, presence, idempotent sends, a bounded inbox wait and explicit acknowledgment. The plugin hooks deliver mail and `mail sent` reports its state. A group admits cooperating seats under one OS account. [Inbox usage](../../usage.md#local-inbox), [hook usage](../../usage.md#hooks)

### Mailbox

A seat needs a mailbox when one of its edges has no native channel. The host's own chat messages stay in use between two seats on one provider where they are allowed, because they already wake the receiver and stamp the sender. Codex collaboration tools reach only a session's own children, which are helpers and not seats.

| Edge | Channel |
| --- | --- |
| Claude colonel to Claude lieutenant | Session message, as today |
| Codex lieutenant to its Codex sergeant, each in its own desktop chat | The host's chat messages where they are allowed, otherwise mail |
| Any seat to its private helpers | The host's own subagent tools. A helper has no seat or mailbox |
| Claude colonel to Codex lieutenant, and back | Mail |
| A script or a watch to a lieutenant, on either provider | Mail |
| An Antigravity roster seat to any joined mail seat | Mail, delivered by its hooks on a turn; the roster itself grants no route ([Antigravity](#antigravity)) |

Mail is kept in the home database, by group. `mail join` opens the caller's mailbox in a group that `group add` has already opened. `mail send` stores an envelope for any open mailbox and refuses an address nobody opened, with the list of open ones. `mail inbox` and `mail who` read.

### Address

`formation mail join <seat> --group <group>` records the session ID and occupant generation. Later calls and hooks find the seat by session ID alone. The opening record's `id_origin` decides whether Scribe is linked. A local group never triggers a Scribe call. An unnamed join can discover the session's existing seat only in a linked group.

A named join commits its Formation binding before contacting Scribe. An ordinary
repeat by the same session returns `unchanged` without contacting Scribe when
the host start is absent or planned. A host-started join can still check
membership. Joining lets Scribe save typed messages from the chat. Formation
alone assigns seats and ranks. Membership grants no delivery route.

For an eligible join, read `scribe group show --json -- <full-id>` once. Require
the exact `id`, `closed: null` and a `seats` array. Scribe accepts prefixes on
reads. A mismatch, closed group or malformed response stops the request.

| Signal on the group | When the session already belongs | Labels sent on join |
| --- | --- | --- |
| `seatless_join` absent or false | The Formation seat's transcript chain contains this session | Seat and rank if known |
| `seatless_join: true` with `memberships` | An exact session match has `active: true`. An empty array means none | None |
| `seatless_join: true` without `memberships` | The session is last in any current transcript chain, regardless of name | None |

Only literal booleans count. A null membership list is malformed. For a missing
membership, make one join with the selected provider, bound caller, author
(roster model or provider) and full group ID. Never retry, replace a session
or fall back to a named call after failure. Failure leaves the Formation binding
intact and child diagnostics private. Unnamed discovery ignores groups advertising
seatless joins because their session labels can be placeholders.

Omitting the seat now warns callers to use
`formation mail join <seat> --group <group>`. Legacy discovery still runs.
The warning goes to stderr on success and into the existing diagnostic on
failure, preserving exit codes and the single JSON error object. Removal
requires the warning to ship in a published release and separate approval.

- **Checked on 2026-11-25:** in the chief's Claude desktop session, `CLAUDE_CODE_SESSION_ID` held the id that scribe lists for the `0-chief` seat. Hook input carries a `session_id` on both providers; trials 1 and 2 confirm it is the same id.
- **The name is a label, not proof.** Any process under the account can pass `--as`. A message stays a request and never approval ([session network](../_archived/0-formation/references/network.md#rules), rules 1 and 2).

### Delivery

The plugin ships two hooks for each provider. Each is one line that calls `formation hook`, so the logic stays in the binary and the hook file seldom changes.

| Hook | What it does |
| --- | --- |
| On the user's message | Adds the seat's unread mail to the turn |
| On stop, mail waiting | Continues the turn with the mail as its next input |
| On stop, no mail | Claude waits in the background. Codex lets the turn end and can be woken by the sender |

The hook marks what it hands over as delivered, which is the receipt the sender can read. The envelope is then in the session's transcript. A seat with no hook, such as a headless worker, still uses `mail inbox` and `mail ack`.

Claude's Stop hook uses `asyncRewake` and exits with code 2 when mail arrives, waking the session with a system reminder. When the hold expires, later mail waits for the next hook, which [a longer hold](#a-claude-seat-after-its-hold) addresses. Both providers ignore hook input naming a subagent.

**A Formation update during a Claude wait.** The waiting process is the old build, and it cannot read a database that a newer build has upgraded. It ends the wait with exit code 2 and one line, which says that Formation was updated and mail may be waiting. The session takes one turn, and the hook at the end of that turn runs the installed build and delivers.

- The old build can no longer release its waiter lease, and a later Stop exits silently while that lease is live. So the turn starts when the lease has run out, at most 45 seconds after its last renewal. A chat that closes in that time takes no turn.
- A wait that had already found its seat or lease gone, and meets the upgrade only when it releases the lease, ends silently.
- A hook whose first read meets the newer database exits 1 with `mail_database` and wakes nobody. An installed build that is still too old therefore cannot wake the session again and again.
- The hook starts no other build and does not retry. Codex and Antigravity Stop hooks do not wait, so none of this applies to them.

### When a seat will read its mail

`mail send` and `mail who` name one state for a seat, and the time it was last active.

| State | Meaning | How Formation knows |
| --- | --- | --- |
| `listening` | It reads new mail now | A Claude seat has a live hook waiter. An idle Codex seat can be woken by the sender (no wake has been claimed for its idle period), or its claimed wake is in flight (its oldest undelivered mail is under 2 minutes old). An Antigravity seat, or one without a hook, was active in the last 90 seconds, as it is while it polls its inbox |
| `working` | It reads its mail when its turn ends | Its host reported the start of a turn and not the end |
| `away` | Somebody has to wake it | None of the above |

A waiter that died counts until its 45-second lease ends. A chat that was closed in the middle of a turn still looks like `working`. An idle Codex seat whose claimed wake has started no turn is `away` once its oldest undelivered mail is 2 minutes old, or when none is waiting, since no later send wakes it. The claim time is not stored: a turn end hands over waiting mail, so the oldest mail at an idle seat is the one that claimed the wake. The bound is twice the minute within which [the queued turn started](#verification).

**Unread mail is reported.** The watch reader looks every 30 seconds for undelivered mail older than 10 minutes at a seat that is `away` (or at an idle Codex seat that still has not started a turn), or older than 60 minutes at one that is `working` and was not active in those 60 minutes. Activity is the start of a turn, a hook or a mail command, so a turn shorter than an hour never causes a notice. It mails the sender, or for watch mail the seat that added the watch, one line that names the oldest receipt, the seat's last activity and how to wake it. A sender gets one notice for each absence of a seat. A notice is never reported itself, `general` gets none, and a retired seat causes none. The notices are watch mail named `unread_mail`. They need no stored state: the notice for a receipt is the record that it was sent. Without a reader there are no notices.

In group g-27, mail waited more than 30 minutes on 26 occasions, the longest for over 12 hours, and nothing told the senders.

### Typed input during a Codex hold

On 2026-11-26 the operator reported that mailbox delivery worked while typed messages to Codex captains appeared to stall.

The old Stop hook waited inside the turn, which kept typed input pending. Seven of fifteen typed messages waited during the observed formation, one for the full 1,800 seconds. [Typed-input observation](#codex-typed-input-observation-2026-11-26)

The new Codex Stop hook checks for mail and returns without a hold. The prompt hook marks the bound seat busy before reading mail. Stop marks it idle before its final check and marks it busy again when it hands over a continuation.

Ordinary sends and the leased watch reader commit mail before checking for a wake. A sender may claim one wake per idle period on the current Codex binding. The seat stays `listening` while that wake is [in flight](#when-a-seat-will-read-its-mail). Formation calls `codex queue --thread <session id> --message <text>` with a fixed line and a timeout. The receiving prompt hook reads the durable envelope. If a send crosses Stop and the hook delivers first, at most one queue line from that idle interval can arrive with an empty inbox. A failed submission leaves the receipt stored for the next normal hook.

The queued line explicitly attributes itself to Formation and carries no envelope content. Apply the usual approval rules to the line and the hook-delivered envelope. The operator refreshes and trusts the plugin hooks when adopting the cutover. [Session network](../_archived/0-formation/references/network.md#rules), [Plugin package](../../usage.md#plugin-package)

### A Claude seat after its hold

The operator approved the longer hold and Trials 6 to 9 on 2026-11-26 ([Decided](#decided), 6). The 3,300-second single-waiter hold is built and shipped in `plugin/hooks/claude.json` and `crates/formation-core/src/app/hook.rs`. Item 5 below remains a proposal for the operator's review; Claude hook runtime changes beyond the 3,300-second hold, host-token storage, rollout, and live-shift trials wait on separate authorization (the operator allowed two changes on 2026-12-27, [Decided](#decided), 7 and 8), and the approved Codex `codex queue` cutover stays unchanged.

**Observed on 2026-11-26 (UTC), by the chief.** A Claude sergeant ended its turn at 03:53. Its seat was last seen at 04:02, when the 540-second hold ended. Three sentry-report envelopes then sat unread in the room (delayed roughly an hour) until the chief sent that chat a native Claude session message at about 05:02. Seats that take turns on a timer, such as the sentry and the chief, were not affected.

**Verified in the hook configuration.** At the time of that incident, `plugin/hooks/claude.json` ran `asyncRewake` with `--event stop --hold 540` and a host timeout of 600 seconds, with no single-waiter guard and nothing waiting after expiry. Today, `plugin/hooks/claude.json` runs `asyncRewake` with `--event stop --hold 3300` and a host timeout of 3,600 seconds, backed by one 45-second per-seat `hook_waiter` lease renewed every 15 seconds.

**Observed versus unqualified limits.** 600 seconds is the documented default timeout of a command hook, and no maximum is documented. [Trial 1](#claude-asyncrewake-trial-2026-11-25) observed a 3,600-second timeout where one waiter delivered after 1,982 seconds and two ran their full 3,300 seconds, and Rust multi-process integration tests verify single-waiter lease claiming, renewal, expiry, and stale-waiter fencing. [Trial 6](#claude-long-hold-trial-2026-12-24) held a headless chat for 43,200 seconds. Everything beyond that remains unqualified: holds longer than 55 minutes in a Claude Desktop chat, live multi-turn Desktop waiter behavior (Trial 7), app quit/reopen behavior (Trial 8), and cross-session messaging socket wakes (Trial 9).

| Dimension | Bounded hold + native-message fallback (in use) | Bounded hold + post-expiry socket wake (proposed) |
| --- | --- | --- |
| Idle, hold waiting | Woken within a second of the send (Trial 1, up to 3,300s) | The same |
| Idle, hold ended or waiter died | Mail waits `stored` until a Claude sender or colonel/lieutenant relay sends `Formation mail waiting`, triggering `UserPromptSubmit` | `mail send` or `watch run` posts one fixed wake line to the chat's messaging socket to start a turn and run `UserPromptSubmit`; native message stays the fallback if the socket call fails |
| Codex lieutenant or headless process after expiry | No direct Claude session-message route; must ask the colonel or the seat's Claude lieutenant to send the native wake line | Any local process under the same OS account can post to the stored socket directly, pending Trial 9 and operator approval of host-token handling |
| Busy recipient | `UserPromptSubmit` on the next prompt or `Stop` at turn end hands over unread mail | The same; how a socket post behaves while busy and in each permission mode (including bypass mode holding cross-session messages for approval) is unqualified until Trial 9 |
| App closed or chat not loaded | Mail waits durably in SQLite for the chat's next prompt; unlike `codex queue`, native session messages do not queue across an app close or unloaded chat | The same: session-bound sockets exit with the chat or app, so the operator must reopen the chat and start a turn |
| Durability | `mail send` commits the envelope to the group's SQLite inbox regardless of waiter state; the `asyncRewake` waiter and native message are volatile triggers only | The same: losing a socket trigger never loses the stored envelope |
| Terminal failure | Dead waiter (`SIGTERM`/crash), expired hold, closed chat, or missing Claude relay leaves mail `stored` (`undelivered`); `mail who` shows `away` and `undelivered > 0`, and the reader tells the sender after 10 minutes. Recovery is explicit, never a standing model polling loop | Also fails if the socket or token is missing, stale, or held by a permission mode; recovery falls back to native-message relay or operator reopen |
| Sender's reply confirmation | `mail send` returns `id`, `receipt`, `held`, `recipient_state` and `recipient_seen`. `held` still means active in the last 90 seconds. `receipt` confirms durable storage; [the state](#when-a-seat-will-read-its-mail) says when the mail will be read, not that it was. Hook handoff is confirmed only later via `mail sent` (`delivered`) or `mail who` (`undelivered: 0`) | The same: neither native-message fallback nor socket wake can confirm turn execution in the `mail send` reply; delivery is observed afterward via `mail sent` or `mail who` |

**Recommended end-to-end delivery and fallback model.** Keep the bounded 3,300-second leased Stop hold plus explicit native-session-message fallback as the verified baseline without standing model turns, run controlled disposable-chat Trials 7 to 9 under separate trial authority, and adopt post-expiry socket wake only after Trial 9 qualifies it and the operator separately approves host-token handling:

1. **The hold spans the shift (built at 3,300s / 3,600s; longer hold not decided).** `plugin/hooks/claude.json` uses `--hold 3300` with a 3,600-second timeout, the range Trial 1 qualified. [Trial 6](#claude-long-hold-trial-2026-12-24) held for 12 hours in a headless chat. A longer shipped hold still needs its own decision, and a check in a Claude Desktop chat.
2. **One waiter per seat (built).** Stop fires at every turn end and each would otherwise start a waiter. `hook_waiter` holds one 45-second lease per seat renewed every 15 seconds, and a later Stop seeing a live lease exits silently without replacing the waiter or consuming mail. Live multi-turn Desktop behavior awaits Trial 7.
3. **The sender is told (built on 2026-12-24).** `mail send` names the recipient's state, and the watch reader reports mail that stays unread, as [When a seat will read its mail](#when-a-seat-will-read-its-mail) describes. The first proposal delivered the notice through the sender's own hook. The reader does it instead, because it runs while the sender is idle.
4. **The fallback is a native session message (in use).** A Claude desktop sender that reads `away` follows with one authorized native line, `Formation mail waiting`, to that open chat, and `UserPromptSubmit` hands over the mail. A Codex seat or a process has no such route: it tells the colonel or the seat's lieutenant, who sends the line. Closed or unloaded chats wait for the operator to reopen them and start a turn. The plugin's mail reference carries this procedure.
5. **A wake from any process (recommended post-expiry tier if Trial 9 passes and the operator approves).** Claude Code documents a session messaging socket (`CLAUDE_CODE_MESSAGING_SOCKET` and `CLAUDE_CODE_MESSAGING_TOKEN`) that a local script can post to, starting a turn in an idle open session. This would give Codex lieutenants and `watch run` a direct post-expiry or dead-waiter recovery path parallel to `codex queue`. Because `CLAUDE_CODE_MESSAGING_TOKEN` is a host-minted credential (`STD-05 §R15`), keeping or passing it through Formation state requires separate operator approval and owner-only (`0700`/`0600`) storage, apart from the 3,300-second hold and the Codex cutover.

| Passed over | Why |
| --- | --- |
| A scheduled wake in each seat | It fires only while the session is open and idle, and each fire is a model turn with nothing to read |
| A background shell waiter started by the seat | A new turn on its exit is documented only for `claude -p`, and the seat must start it again every turn. The Stop hook does that by itself |
| Channels | Research preview, set up from a terminal, enabled by an organisation's owner. Desktop support is not documented |
| `claude --resume <id> -p` against a chat the app has open | Nothing documents two processes on one session, and the Codex equivalent failed in trial 5 |
| Remote Control | It carries a person's messages from a phone or browser and offers a process nothing |

### Antigravity

Antigravity is a roster host: set `host` to `antigravity` to staff its conversation as a seat. The roster describes seats and proposed routes but grants no routes. Its hooks deliver mail on a turn; idle wake and blocking-request desktop notifications remain unavailable until qualified on the receiving host. Its mechanics are in [Antigravity mechanics](../../../plugin/skills/formation/references/provider-antigravity.md).

Its hooks, `PreInvocation` and `Stop`, deliver mail only when the conversation takes a turn. Neither holds a turn open, and no sender can wake an idle Antigravity conversation.

| Capability | Status | Basis |
| --- | --- | --- |
| Conversation binding from `ANTIGRAVITY_CONVERSATION_ID`, and hook output for both events | Verified by build tests. Not run in a live conversation | `hook antigravity` and `mail antigravity` tests |
| The plugin's hooks load as one hook with both events | Verified by `agy plugin validate --strict` | Validator run on `plugin/` |
| Mail reaches a live conversation through the hooks, and a `Stop` continuation does not loop | Not verified | Trial 10 |
| Idle wake, from a sender or from a running `formation watch run` | Not available: the local `agy` binary has no `QueueMessage` method, and the wake path queues only for an idle Codex binding | `crates/formation-core/src/app/wake.rs` |
| Blocking-request desktop notification | Not available: no Antigravity host notification has been qualified | — |
| Roster `host: antigravity` | Supported | `crates/formation-store/src/contract/roster.rs` |
| `invoke_subagent` and `send_message` carrying seat mail | Not exercised. Whether a subagent's hooks run under its own conversation id is unknown | — |

### Watch

`formation watch add` stores a probe, its recipient and schedule in the group. `formation watch run` reads the set with a single leased reader and standby takeover. A probe is a command that prints one line per item as `<fingerprint><TAB><text>`, the shape the skill's `ci-read.sh` uses. The reader mails each new fingerprint. Handover state lives in the group across reader changes. A failed read is mailed once and becomes reportable again after a successful read.

The binary runs probes without a model. New sources use new scripts. A caller that needs the result in its own turn uses `formation watch wait` to block for new items. The [watch set design](../watch/2_design.md) describes how seats change the set while a reader runs and how to list the reader and each watch's last result.

### What changes in the first build

| First build | Proposal | Why |
| --- | --- | --- |
| A seat is proven by a key file, named on every call | A seat is a name, found from the session id | The group serves sessions under one OS account, and any of them can read the keys. The key only prevents a slip, and the session id prevents the same slip with no file to pass |
| `send` refuses a recipient not seen for 90 seconds | `send` stores it. The reply's receipt proves storage, and `recipient_state` says when it will be read. `mail sent` shows later whether a hook delivered it | A lieutenant between two turns is the usual case, and its mail must wait for it |
| A sentry child waits on the inbox for its parent | Claude Stop waits in the background. Formation queues a wake for an idle Codex seat | The local sentry trial found that an idle Codex parent started no turn on its child's report |
| An envelope has no time | An envelope carries when it was sent | Mail can wait for hours, and its reader needs its age |

Idempotent sends, the body limit and the audit of join and send stay as built.

### Set aside

The relay, route grants and receipt ladder from the first scope remain in the document history. Queue wake applies to the current local Codex binding under the [delivery rules](#delivery).

## Verification

Each trial is run on the exact desktop build and recorded here before the capability is claimed.

1. **Claude, idle wake.** A Stop hook with `asyncRewake` waits on the installed `mail inbox --wait`. The chief goes idle and a second seat sends. Pass: one new turn in the same chat, carrying the mail. This also settles whether the Stop event accepts `asyncRewake`. Run on 2026-11-25: it passed, with the limits recorded under [Evidence](#claude-asyncrewake-trial-2026-11-25).
2. **Codex, hold and continue.** Passed on desktop build 26.1120.41243. The same chat received three scheduled envelopes and a fourth after a half-hour hold. See the [trial record](#codex-stop-hook-trial-2026-11-25) for typed input and timeout observations.
3. **Codex, fallback for the original hold.** Trial 2 passed on the tested build, so this fallback trial was unnecessary.
4. **Build:** the mailbox changes, then `formation hook`, then `watch`. Then one formation day with a Codex captain, read against the table below.
5. **Codex, wake by queue.** Plain queue started a new turn and ran the prompt hook within a minute in the exact disposable chat on desktop build 26.1120.50957. A busy chat queued the line for the next idle period. With Desktop closed, the line remained queued until the app reopened and loaded the target chat. [Pinned trial record](https://github.com/constellation-works/formation/blob/f390829a1764a4aa80a05b8044f0e069d7f99e03/docs/design/shift-messaging/1_scope.md#codex-queue-wake-trial-2026-11-25)

Trials 7 to 9 belong to [A Claude seat after its hold](#a-claude-seat-after-its-hold). The operator approved running Trials 6 to 9 on 2026-11-26 ([Decided](#decided), 6) under separate trial authority; any live-chat trial or runtime rollout beyond the 3,300-second hold still needs separate authorization. Trial 6 has run, headless, as item 6 below records. Trials 7 to 9 run in an isolated disposable Claude Desktop chat with a scratch room and scratch plugin, keeping every live shift seat and host credential out of tests.

6. **Claude, long hold (passed in a headless chat on 2026-12-24 and 25).** One waiter held for 13,803 seconds and the next for 43,200 seconds. Each message then started one new turn in the idle chat. [Trial record](#claude-long-hold-trial-2026-12-24). A first run on 2026-11-26 was reported by the chief without a pinned record: its waiter received `SIGTERM` after 12,628.6 seconds, before the send. The rerun did not show that again, and its cause stays unknown. A Claude Desktop chat has not been tried above 55 minutes.
7. **Claude, one waiter (pending live Desktop check).** Five turns end during one wait in the disposable chat. Pass: one waiter process is left, and a send still wakes the chat. Multi-process `formation hook` integration tests already cover single-waiter leasing, but live Desktop behavior remains unobserved.
8. **Claude, app restart (pending).** The app is quit and reopened during a hold. Recorded: whether the waiter is gone, and when the chat next receives mail.
9. **Claude, wake by socket (pending).** After the original Stop hold has expired in an active disposable chat, a detached shell sends one Formation mail envelope and posts one fixed wake line to the chat's messaging socket (`CLAUDE_CODE_MESSAGING_SOCKET` with `CLAUDE_CODE_MESSAGING_TOKEN`). Pass: one new turn starts in the same disposable chat after hold expiry, and `UserPromptSubmit` hands over the waiting mail. Recorded: what a hook sees of the socket and token, how the wake line is labelled in the chat, and behavior while the chat is busy and in each permission mode.

10. **Antigravity, hook and continue (planned, not run).** Install the plugin from `plugin/` on a disposable Antigravity build, join one conversation by hand to a scratch room, and send it mail from a second seat while it is idle. Pass: the next turn's `PreInvocation` adds the mail, and a `Stop` with mail continues the turn once. Recorded: the build and `agy` version, whether the same mail is delivered again on a later `Stop`, and whether a subagent's hooks run under its own conversation id.

Trial 5 exercised the provider queue and prompt hook. The built-executable integration tests exercise Formation's ordinary send, watch reader and turn-end ordering with a fake queue. The Linux validation host has no disposable Desktop chat for a live test of the integrated send.

| Measure | 2026-11-25 | 2026-11-26, first day on seat mail | Target |
| --- | --- | --- | --- |
| Routing comments on a captain's task record | Every message between the chief and the Codex captain | Two chief notes among 81 comments on one captain's record. One answer was also written on a second captain's record | None |
| Longest wait for the chief to learn of the Codex captain's answer | 40 minutes | 4 to 9 seconds over the six sends that were timed, all delivered by the hook. Not every send was timed, so no longest wait is known | Under a minute while a hold is waiting |
| Sentry turns in an hour with nothing new | One per read | Not counted. A sentry ran for five hours and its empty turns were not recorded | None |

The first day was the formation of 2026-11-25 to 2026-11-26: a Claude chief with Codex captains, on seat mail and the hooks from 00:12Z on 2026-11-26. The first target was missed: two routing notes remained against a target of none. The second was met for each of the six sends that were timed. The third has no observation, so the stage stays `building`.

**Sources and method.** Times are UTC. Each figure above has the record and method listed here.

- **Routing.** The Codex captain's assignment comment list, from 2026-11-26, has 81 comments. The chief wrote two of them: a takeover routing note at 00:19:32Z and a standards-relay note at 00:31:47Z. The captain's entry at 00:31:47Z matches the relay note and anchors the count. An independent recheck on 2026-11-27 read the record's comments, counted them and grouped them by author, and reproduced 81 with the same two chief notes. The second captain's mirrored answer is in the chief's first-shift mail log at 00:36Z on 2026-11-26.
- **Latency.** The send and observation times come from the chief's first-shift mail log for 2026-11-26, 00:15Z to 01:34Z, with corroboration from the captain's record at 00:30:53Z. A send's latency is its recorded send time subtracted from its recorded hook observation. Where only a read or acknowledgement time was recorded, the value is an upper bound. Receipt 8, for example, was sent at 00:25:28Z and observed at 00:25:35.550Z, within 8 seconds. The six timed sends and their 4 to 9 second range are reported by the close-out reconstruction of these measures. That reconstruction is a summary and was not reproduced independently for this document. The range covers those six sends only. It is not a full-day maximum, and no longest wait is known because not every send was timed. Receipt 9 was sent at 00:28:45Z and acknowledged at 00:28:57Z, but no hook observation time is recorded for it, so its 12-second send-to-acknowledgement interval is not counted as a delivery latency.
- **Sentry.** The five hours is the sentry's approximate staffed interval, from the first-shift chief's staffing and close-out records for 2026-11-26. It is not a measured duration. Empty turns were not counted, so the table gives no count.
- **Baselines from 2026-11-25.** The 40-minute wait has unverified provenance, since no dated record cited here supports it. The sentry baseline of one turn per read describes the read pattern; no count was recorded, so it is unverified as a measured figure.
- **Hook start.** The chief-side plugin setup log for 2026-11-26 records the Claude plugin's `installedAt` time as 00:12:02Z. After reload, the first observed Stop-hook self-test was sent at 00:13:23Z and read at 00:13:27Z. The recorded install time is distinct from the first observed test delivery.

On the next formation day, time every captain-to-chief send and count the sentry's empty turns after the operator refreshes and trusts the Codex hooks.

What broke that day:

- The Claude plugin cache had no mail hooks until the operator refreshed it at 00:12Z; before that the chief read mail with a hand-run wait.
- A captain-side hook record for 2026-11-26 documents one busy-turn delay: chief-to-captain receipt 13 was sent at 00:31:30Z and delivered to the Codex Stop hook at 00:35:43.967Z, an elapsed 253.967 seconds (about 4m14s). The captain rechecked the subtraction on 2026-11-27. This is one documented case; the full-shift maximum was not measured.
- A Codex Desktop update interrupted a captain's Stop hold.
- Typed input to a Codex captain stalled behind its 1,800-second hold.
- A Claude seat's 540-second hold ended and three envelopes waited about an hour, until a native message woke the seat.
- A new binary migrated the room schema while old-binary watches and hooks were running, and they exited with `mail_database`.
- The watch probes needed operator permission in the reader's shell, and the shared watch lost coverage.
- A Codex captain left unheld after its last turn was not woken by later mail and never answered the close-out. The record does not say whether the queue wake was tried for that seat.

## Decided

On 2026-11-25 the operator approved the four recommendations in the initial design.

1. **A seat is a name.** The key files go ([decision](4_decisions.md#a-seat-is-a-name-not-a-credential)).
2. **Mail is delivered by the two hooks.** The cost is one review of the plugin's hooks in Codex, repeated whenever the hook file changes.
3. The operator approved replacing the Codex hold with plain queue after trial 5 on 2026-11-26.
4. The relay and grants are outside this scope.
5. **A Codex seat holds nothing and is woken by `codex queue`,** as [Typed input during a Codex hold](#typed-input-during-a-codex-hold) describes. The Claude hold stays.
6. **The Claude hold spans the shift, with one waiter per seat,** and trials 6 to 9 run, as [A Claude seat after its hold](#a-claude-seat-after-its-hold) describes. The socket wake is not decided. The colonel of g-27 approved the notice to a sender on 2026-12-24, under the operator authority the operator gave for that week.
7. **A waiting Claude session takes one turn after a Formation update.** The operator allowed this change to the Claude hook on 2026-12-27. [How it works](#delivery).
8. **A waiting Claude hook reads the group's watches while no reader is alive.** The operator allowed this on 2026-12-27, after a trial in a desktop chat. [How it works](../watch/2_design.md#a-waiting-claude-hook-reads).

The operator assigned the Codex trials to the Astra crew. On 2026-11-26 (UTC) the operator confirmed the queue cutover after trial 5 and approved building the longer Claude hold and running its four trials.

## Evidence

Read from the providers' documentation on 2026-11-25 through a summarising fetcher. The live trials below record what was observed on each build.

- **Claude Code hooks.** `asyncRewake` runs a command hook in the background and wakes the session on exit code 2. A Stop hook continues the turn with `decision: block`. Hooks also run inside subagents, where the input carries `agent_id`. Added context is capped at 10,000 characters. Plugins ship hooks. Which events accept `asyncRewake` is not documented. [Hooks reference](https://code.claude.com/docs/en/hooks)
- **Codex hooks.** On by default, with Stop, UserPromptSubmit and subagent events. A Stop hook continues the turn the same way. An async hook's output waits for the next user turn, and finishing a hook starts none. Added context is capped near 2,500 tokens. Plugin hooks are reviewed and trusted once per content hash. [Hooks](https://learn.chatgpt.com/docs/hooks)
- **Codex, no idle wake.** No documented way starts a turn in an idle chat that the desktop app owns. Two leads for trial 3: a user reports that an undocumented `wake_on_agent_messages` feature flag woke an idle parent for its own children ([report](https://github.com/openai/codex/issues/61901)), and `codex queue --thread` queues text for an existing session without saying whether it starts a turn ([CLI reference](https://learn.chatgpt.com/docs/cli/reference)).
- **Codex source, read on 2026-11-26** at commit [`f79875c`](https://github.com/openai/codex/tree/f79875c) by a research agent. This is a reading of code, not documented behaviour, and the desktop app's own code is closed. A message sent during a running turn is pushed onto that turn's pending input (`codex-rs/core/src/session/turn_input.rs`). The Stop hook is awaited with no race against input, and the same turn then runs again with the pending message (`core/src/session/turn.rs`, `core/src/tasks/regular.rs`). `UserPromptSubmit` runs when pending input is drained (`core/src/hook_runtime.rs`). The Stop hook's input holds `session_id`, `turn_id`, `transcript_path`, `cwd`, `hook_event_name`, `model`, `permission_mode`, `stop_hook_active` and `last_assistant_message` (`hooks/src/schema.rs`). `codex queue` calls an experimental `thread/queue/add` on the shared daemon, which starts a turn if the thread is loaded and idle and otherwise at the next idle (`ext/queue/src/service.rs`). `wake_on_agent_messages` is a feature flag under development, off by default. The command-line interface labels pending input "press esc to interrupt and send immediately".
- **Claude Code channels** can also push an event into an open session. They need a running server, so the hook is tried first. [Channels](https://code.claude.com/docs/en/channels)
- **Claude Code, read on 2026-11-26** through a summarising agent, for [A Claude seat after its hold](#a-claude-seat-after-its-hold). The documentation claims below are research, not trial results. [Trial 6](#claude-long-hold-trial-2026-12-24) qualified a 12-hour hold in a headless chat. Trials 7 to 9 remain untrialled, and holds above 55 minutes in Claude Desktop and socket wake remain unqualified.
  - A command hook's timeout defaults to 600 seconds with no stated maximum, and it is enforced on an `asyncRewake` hook. An `asyncRewake` hook wakes an idle session. [Hooks reference](https://code.claude.com/docs/en/hooks)
  - Each session binds an inbox socket. A hook or a script posts to it with `CLAUDE_CODE_MESSAGING_SOCKET` and `CLAUDE_CODE_MESSAGING_TOKEN`, and an idle receiver starts a new turn. The message counts as another session's, and a receiver in bypass mode holds it for approval. Both variables were set in a Claude desktop session's shell on 2026-11-26; their values were not read. [Cross-session messaging](https://code.claude.com/docs/en/cross-session-messaging)
  - A background command keeps running after the final response, and a local desktop session sets it no time limit. A new turn on its exit is documented only for `claude -p`. [Tools reference](https://code.claude.com/docs/en/tools-reference), [headless](https://code.claude.com/docs/en/headless)
  - Scheduled tasks fire only while the session is running and idle, at intervals of a minute or more, with no catch-up. [Scheduled tasks](https://code.claude.com/docs/en/scheduled-tasks)
  - Channels are a research preview started with `claude --channels` in a terminal, and an organisation's owner enables them. Remote Control sends a person's messages into a local session and documents no interface for a process. [Remote Control](https://code.claude.com/docs/en/remote-control)
- **Open requests:** a [desktop external-wake API](https://github.com/openai/codex/issues/61773) and [idle chats waking on agent messages](https://github.com/openai/codex/issues/63220). Neither has a maintainer reply.

### Codex queue wake trial, 2026-11-26

Trial 5 used ChatGPT desktop build 26.1120.50957 on macOS, its bundled Codex CLI
0.171.0-alpha.13.2, and Formation 0.1.0. The existing disposable “Formation test
captain” chat (`01a210e7-decf-7e03-b35a-50660ca46d82`) finished its setup turn and
reported idle. The investigator sent each queue probe from a local shell.

| Case | Observation |
| --- | --- |
| Idle wake | The plain queue call returned at 03:35:10 UTC. One turn with trigger `queue` began in the same chat at 03:35:13.640 UTC (`01a215eb-efdf-7893-8aa3-b820887296f5`). Desktop history showed `queue probe pr26-idle-3c7f1b` as a user message. The chat replied with the exact nonce while unattended. |
| Prompt hook | The chat was idle before it was temporarily bound to a disposable Formation room. Receipt 1 was stored with `held: false`. A queue line containing one nonce started a turn about nine seconds later (`01a215ef-724f-7211-a233-72e0ce5aabbb`). `UserPromptSubmit` injected the envelope and a second nonce as developer context at the start of that same turn. The sender's receipt changed from `stored` to `delivered`, and the reply included both nonces. The temporary binding was removed during the controlled pause before Stop. |
| Busy chat | A second send at 03:36:36 UTC remained in the queue while the first turn was running. The first turn completed at 03:36:53.230 UTC. A separate queue-triggered turn began at 03:36:53.236 UTC and echoed the second nonce. |
| `--resume` | The CLI accepted the submission and warned `start a local daemon or specify a server with --remote`. The explicit resume attempt failed. The already-loaded desktop chat picked up the line about two seconds after the send. |
| Keyboard input | The operator entered `keyboard probe c84be1` during queue-triggered turn `01a215fe-13af-7dd0-8503-ea70cb0bec53`. The input interrupted the 120-second tool wait after 16.4 seconds. The transcript recorded the line as a user message in the same turn at 03:55:20.954 UTC, and the final reply echoed it about three seconds later. |
| App closed | The shell verified that the desktop and its bundled Codex processes had exited. The plain queue call succeeded at 03:56:06.797 UTC and stored message `01a215ff-0ef3-7fe1-917d-be57873c04e8`. The app relaunched about ten seconds later. The message remained queued for nearly two more minutes while the target chat was unloaded. The investigator opened the chat at 03:58:07 UTC without submitting input. The queue started turn `01a21600-e951-7101-a08a-2af2d083fc87` at 03:58:08.213 UTC. The chat echoed the nonce and the queued row cleared. |

The loaded, idle desktop wake and prompt hook both met the one-minute criterion.
Trial 5 did not exercise Formation's send integration or the turn-end race; the built-executable integration tests now cover both, as described in Verification.

### Local sentry trial, 2026-11-24

On macOS, a Claude Desktop Code chief (Claude Desktop 6.28899.6) sent a fresh message through Formation to a Codex Desktop captain (desktop build 26.1120.41243). Before the send, the captain spawned its own sentry and completed its setup turn. The host reported the captain idle. A single blocking inbox call in the child returned the chief's message ID, body and receipt 1. The child repeated all three in its final answer. The parent history recorded child completion but still showed the original setup turn as its latest turn over three minutes later.

A second control isolated explicit child-to-parent messaging. The same captain spawned another sentry and went idle. Only then did the investigator release the sentry to read the original unread envelope. The child explicitly sent the receipt, ID and body to its parent through the Codex collaboration tool and finished. At the readback 41 seconds after child completion, the captain still showed its second setup turn as the latest turn and receipt 1 remained unread.

These observations qualify the inbox and the Codex child's ability to receive. Both parent-wake attempts remained unconfirmed on this build. A live parent waiting on its child, a CLI queue send, and a follow-up typed into the parent are different experiments. The reverse direction was deferred after the operator narrowed this trial to Codex.

### Codex Stop-hook trial, 2026-11-25

A shell sender and a captain in Codex Desktop shared a throwaway Formation 0.1.0 room on macOS. The operator reviewed and trusted the hook and agreed to type during the hold.

1. **Build and configuration.** Desktop 26.1120.41243, bundled Codex CLI 0.171.0-alpha.13.2. The trusted project’s temporary `.codex/hooks.json` was:

   ```json
   {
     "description": "Temporary Formation mailbox trial for one Codex chat",
     "hooks": {
       "Stop": [
         {
           "hooks": [
             {
               "type": "command",
               "command": "/usr/bin/python3 -I /private/tmp/formation-stop-trial.0Jf8DVXH/stop.py",
               "timeout": 1900
             }
           ]
         }
       ]
     }
   }
   ```

   The command read the Stop event from stdin. For the armed captain it waited on `formation mail inbox --wait` in intervals of up to 900 seconds and returned the first unread envelope as the reason for a block. The captain acknowledged each receipt after seeing the body in this chat.

2. **Scheduled deliveries.** The shell sent `trial-1`, `trial-2` and `trial-3` at 30, 300 and 600 seconds after arming. Each arrived as a hook prompt in the same chat with the sender’s exact body. Their distinct body suffixes were `565c872788`, `43b8c70245` and `fbf0c381b0`; the captain acknowledged receipts 1, 2 and 3 respectively.
3. **Typed input.** The operator typed the trial string `hold probe`. The second hook invocation returned receipt 2 after 240 seconds. The chat showed its envelope followed by the typed line before the captain replied. The operator reported that the typed line appeared immediately in the chat. The captain received it, and the hook log shows that the mailbox receipt released the hold.
4. **Long hold.** The largest timeout tried and accepted was 1,900 seconds. A single Stop invocation held for 1,810.7 seconds across multiple CLI waits, then delivered `long-hold` with the body `Formation long-hold check afd3398470`. The captain acknowledged receipt 4. The maximum accepted timeout remains undetermined.
5. **Session identity.** All four deliveries passed the hook’s exact comparison between stdin’s `session_id` and the value read from `CODEX_THREAD_ID` in the captain’s shell.
6. **Child Stop events.** A child completed its assigned turn. Its recorded lifecycle and the trial log did not establish whether its own Stop ran or included `agent_id`. The hook filtered on the captain’s session ID before it logged events, so a child with its own ID would leave no entry there.
7. **Continue limit.** The first Stop event had `stop_hook_active: false` and the next three had `true`. The captain called tools between deliveries. No limit was reached in this sequence; the maximum without intervening tool calls remains undetermined.

hold works

### Codex typed-input observation, 2026-11-26

Three Codex captains ran in Codex Desktop during one formation, with the plugin's shipped hooks and its 1,800-second hold. The sessions report bundled Codex CLI 0.171.0-alpha.13.2, the build of the trial above, and Formation was 0.1.0. This is a reading of the three session files afterwards, by event kind and timestamp only. It was not a planned trial, and nobody noted when each message was typed.

1. **A held seat is in a turn nearly all the time.** Over about two and a half hours each session recorded three turn starts, two interrupts and no completed turn.
2. **Fifteen typed messages were recorded.** Eight were recorded within 32 seconds of other activity in the session. Six were recorded in the same second as a mail delivery, after 24, 66, 715, 923, 967 and 1,283 seconds in which the session recorded nothing. One was recorded after exactly 1,800 seconds of nothing, with no mail.
3. **A hold that runs out hands the message to the same turn.** The 1,800-second case was followed by no new turn start.
4. **The session file shows nothing while a message waits.** A file records a message when the model receives it. The quiet time before a message is therefore the longest it can have waited, and a hook cannot find a waiting message by reading the file.

`a typed message waits for the hold`

### Claude asyncRewake trial, 2026-11-25

Run in one Claude desktop Code session on macOS: Claude Code 2.1.332, desktop app 7.37095.0, formation 0.1.0. The session under trial was a formation captain. The operator approved loading the hook, agreed to type during a wait and approved the rerun after the first run was stopped.

1. **Configuration: observed.** A scratch plugin, installed at local scope, shipped one Stop hook: `{"type": "command", "command": "sh stop-hook.sh", "asyncRewake": true, "timeout": 3600}`. The script joined a scratch room as `seat` and looped on `formation mail inbox --wait 60`. On mail it acknowledged each receipt, printed the envelope to stderr and exited with code 2. With no mail after 3,300 seconds it exited with code 0. A second seat sent from a detached shell script.
2. **Stop accepts `asyncRewake`: observed.** The session went idle while the hook ran, and took turns normally during the wait. The operator typed twice during a 33-minute wait (`/compact`, then a question). The turn ran as usual and the waiting hook process survived it. Each turn that ended during a wait fired Stop again, which started a second hook process beside the first.
3. **Idle wake: observed.** Four sends, four wakes. Each gave one new turn in the same chat. The envelope arrived as a task notification titled "Stop hook feedback", with the hook's stderr inside a system reminder that begins `Stop hook blocking error from command "Stop":`. The three short waits delivered 62 or 63 seconds after the hook started, which is the sender's delay.
4. **Long hold: observed to 33 minutes. The ceiling is not determinable from this trial.** A hook process that had waited 1,982 seconds delivered a send within a second. Two other hook processes ran their full 3,300 seconds and exited on their own. `claude plugin validate` accepted `timeout` values of 86,400 and 999,999,999, but no wait longer than 55 minutes was run, so the timeout the app enforces above 3,600 seconds is unknown.
5. **Session identity: observed.** The hook's stdin carries `session_id`, and it equals `CLAUDE_CODE_SESSION_ID` in the session's shell.
6. **Subagents: observed.** Stop did not fire when a subagent finished. SubagentStop fired instead, with `agent_id` and `agent_type` in its input. Subagents the app starts on its own also fire SubagentStop, with an empty `agent_type`.

Two limits showed up that the design did not expect:

- **A plugin's scope is the project folder, not the session.** The first run was stopped because the hook also started in the other sessions open in the same folder. Each of them held a waiter on the trial seat, and one could have taken the mail. Disabling the plugin did not stop hook processes already running, and a session that had not reloaded kept running whatever script was on disk. The rerun's script exited at once unless stdin named the trial session.
- **Stop fires on every turn end, not once per idle period.** Without a guard a seat gathers one waiter per turn. The rerun kept a pid file and exited at once while its waiter was alive.

`wake works with limits:` the hook must check `session_id` against its seat, because the plugin loads in every session in the folder; it must keep one waiter per seat, because Stop fires again on each turn end during a wait; and a hold longer than 55 minutes was not tried here.

### Claude long-hold trial, 2026-12-24

One headless Claude Code chat on macOS, Claude Code 2.1.355 as bundled with the desktop app, with streamed input and no tools, user settings, plugin or Formation store. Its only hook was a Stop hook with `asyncRewake` and a timeout of 86,400 seconds. The hook waited for a timed test message, checked every five seconds, and logged any signal it received.

| Wait | Started (UTC) | Message (UTC) | Held | Result |
| --- | --- | --- | --- | --- |
| 1 | 2026-12-24 14:13:07 | 14:14:07 | 60 s | One new turn |
| 2 | 2026-12-24 14:14:09 | 18:04:12 | 13,803 s | One new turn |
| 3 | 2026-12-24 18:04:13 | 2026-12-25 06:04:13 | 43,200 s | One new turn |

No wait was cut short, and the hook logged no signal. The chat was closed at 06:05:07 with exit code 0, and no process was left. 43,200 seconds is the longest wait tried, not a limit that was found.

The trial does not cover a chat in Claude Desktop, quitting or updating the app, or a Mac that sleeps: this one stayed awake. The message was the test's own and not Formation mail.

`a 12-hour hold wakes a headless chat`

## Concerns & Honest Limitations

Read against these limits, the shipped `formation hook` finds its seat from `session_id` and exits silently when unjoined or inside a subagent (`agent_id`). For a positive-duration Claude `Stop` hold (`--hold 3300`, host timeout `3600`), it acquires one 45-second `hook_waiter` lease per seat (renewed every 15 seconds) and delivers waiting mail inside a single write transaction so only one waiter hands mail over. Remaining limits: `asyncRewake` holds beyond 55 minutes remain unqualified in Claude Desktop (Trial 6 passed 12 hours in a headless chat only), live Desktop Trials 7 to 9 remain unrun, and `mail send`'s `held` field reports 90-second `seen` recency rather than verifying an active waiter lease.

## Task References

- [openai/codex#61901](https://github.com/openai/codex/issues/61901) reports a parent waking on its children's messages.
- [openai/codex#61773](https://github.com/openai/codex/issues/61773) requests an external wake API for desktop chats.
- [openai/codex#63220](https://github.com/openai/codex/issues/63220) requests that agent messages wake idle chats.
