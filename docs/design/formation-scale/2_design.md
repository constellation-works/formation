---
title: Formation — Scale design
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-10
last_validated: 2026-12-10
status: Draft
feature: formation-scale
doc_role: design
type: design
summary: How a shift staffs several advisors and runs a design round, how captains are segmented into divisions under chiefs with one chief above them, how grants, requests, mail, watches and close-out work across divisions, and every place that ties a role to a model today.
tags: [formation-scale]
paths: ["plugin/skills/formation/**", "crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**", "crates/formation-core/src/app/mail/**"]
related_features: [0-formation, roster, delegated-authority, shift-messaging, watch, role-reference]
related_artifacts: []
---

# Formation — Scale design

This is a proposal. None of it is built. It covers advisors beyond one, chiefs beyond one, what
changes in the room when a shift has divisions, and the separation of role from model. It
leaves the request commands, the grant catalog and the roster format as they are except where
a section names a change. The terms are in the [overview](1_overview.md#2-core-concepts).

## 1. Advisors

**Names.** An advisor is `0-advisor-<n>`, counted from 1. A shift with one advisor names it
`0-advisor-1`. The bare `0-advisor` goes, so a name has one shape whatever the count. The skill
stops addressing an advisor by a fixed name. The chief's role file says "your advisors", and
the roster says who they are.

**Staffing.** A chief starts an advisor on first need, or the admiral opens one. Each has its
own record, as today. Each reports to one chief and messages only that chief. There is no
limit, and each one needs a reason: an ask that would otherwise wait behind another, or a
round.

**Routing.** An advisor takes asks one at a time, as today, and one marked `now` goes first.
With several advisors the chief picks:

| The ask | Goes to |
|---|---|
| A follow-up on something an advisor already answered or wrote | That advisor. Its record holds the thread |
| A new ask | An advisor that has answered everything sent to it. If none has, the one with the fewest asks outstanding |
| A second reading of a draft design | An advisor other than its writer |
| A design the admiral wants to compare | A round (§2) |
| An ask from a division chief that has no advisor | Its parent chief, which routes it to one of its own |

A subject that several units keep asking about is a specialist's, as today. An advisor is not
tied to a subject.

## 2. A design round

A round gives one design task to two or more advisors. Each writes alone and the admiral picks.
The admiral orders a round; a chief does not start one on its own, because it costs the design
once per advisor.

The round's rules go into the advisor's and the chief's role files once, under the name
"round". The chief's order is then one line: the task, the word round and a letter.

| Step | Rule |
|---|---|
| The brief | The task's description and acceptance criteria are the whole brief. The order adds a letter and nothing else |
| A later addition | Goes to every advisor in the round at once, in the same words |
| Where each writes | Its own worktree and its own branch, `design/<task>-<letter>`, as a draft pull request whose title and body name no seat and no model |
| What each may read | The task, the code, and its own earlier work. Not another letter's branch, worktree or pull request, and not comments on the task about the round |
| Where it reports | The pull request number goes to the chief by message. Nothing about the design is written on the task until the admiral has picked |
| When the chief compares | Once every letter answers the same questions. If an addition reached one letter late, the chief waits for it |
| What the admiral sees | One request of class `design` whose options are the letters, with the chief's recommendation and where the drafts differ |
| After the pick | The chosen draft goes to that repository's captain to land. The other is closed with one line naming anything the admiral wants carried over. The advisors may then read each other's drafts |

**What keeps the drafts independent** is that advisors cannot message each other and the rules
above. Nothing locks it. Every seat runs as the same user and can read every worktree on the
disk. A commit trailer and the `owner` line of a design doc name the model family, so a round
between two models is not blind to anyone who reads the commits. The chief presents the
rendered documents by letter.

## 3. Divisions

**Shape.** A division is a chief and the captains under it. A division chief is a seat with
role `chief` whose `reports_to` is another chief. It reads the chief's role file. There is no
new rank and no new role in the roster. One chief, the shift chief, has no chief above it.

Two levels of chiefs hold sixty-four captains at a span of eight. A third level would work the
same way and is untried.

**When.** A shift whose captains fit inside one chief's span has no divisions, and nothing in
this section applies to it. The span is a house number. Where the house gives none it is eight
direct reports, counting captains, advisors and chiefs. The one shift measured ran five
captains with errors that came from relay volume, and its chief put the limit nearer eight.

**By what.** By subject. Workspaces that send each other work, or that one ruling tends to
bind together, share a division. The ruling that took eight messages bound four repositories
that adopt the same standards. Had those been one division, it would have been settled by
their chief and never crossed. A workspace is in exactly one division. Provider, host and unit
size do not decide a division.

**Who decides.**

| Source | What happens |
|---|---|
| The order names divisions | The chief staffs them as named |
| The order names none, and the house file records standing divisions | The chief applies the house's |
| Neither, and the captains exceed the span | The shift chief proposes a segmentation in its first reply and staffs on the admiral's answer |
| Mid-shift, a chief's direct reports pass the span | It says so once, with a proposed split. Adding a chief is the admiral's: the `staffing` class covers a rank inside a unit, not a chief |

**The order.** `formation core: squad orbit, solo scribe; web: duo site, solo docs` names two
divisions. `formation add solo canon to core` adds a unit to one. An order with no division
names reads as it does today.

**Names.** A division name is at most eight lowercase letters or digits.

| Seat | Name |
|---|---|
| Shift chief | `0-chief` |
| Division chief | `0-chief-<division>` |
| Advisor | `0-advisor-<n>` |
| Aide, captains and the seats under them, specialists | Unchanged. A workspace is in one division, so a captain's name needs no division |

**What each chief commands.**

| | Shift chief | Division chief |
|---|---|---|
| Staffs | Division chiefs, the aide, its own advisors, specialists | Its captains, and its own advisors when it needs one |
| Commands | Division chiefs. No captain directly | Its captains: everything the chief's role file says today, inside its reach |
| Holds first | What a division chief passes up or opens | Its captains' requests |
| Keeps | The roster, the house catalog load, the admiral's waiting list | One attention owner per workspace in its reach, the two-hour read of merged pull requests |
| Closes | The shift | Its division |

**A middle seat must not weaken what passes through it.** The project design has a standing
rule against a weaker seat in the middle of a reporting line. A division chief is a middle
seat, and this design does not fix its model (§9). Two things stand in for model strength.
First, `request pass` moves the request itself, with its ask, options and history, so the
middle seat adds a recommendation and rewords nothing. Second, a division chief earns its seat
by settling. Close-out already counts the requests each tier settled and passed. A division
chief that passed everything on was a relay, and the next shift does not staff it.

## 4. Who the admiral hears from

The admiral may type in any chat, and that seat answers him there. That is unchanged.

Unasked, one seat brings him things: the shift chief.

- Only the shift chief mails the admiral's seat. Today any seat with role `chief` may
  (`only_the_chief`, `crates/formation-core/src/app/mail/send.rs`). The check becomes "a chief
  with no chief above it". A division chief that tries gets the refusal every other seat gets,
  and opens or passes a request instead.
- He has one queue, `formation request list --waiting admiral`. The shift chief presents it at
  each wake and at the end of any turn he is in, and announces a blocking request once. Both
  are its duties today.
- A division chief reports upward for three things, as a captain does: it is blocked, it needs
  a decision, or work it was ordered to do is finished. Everything else goes on its record.
- The shift chief does not relay events one at a time. Between asks, the admiral's view of the
  shift is the waiting list and the settlements made since he last looked
  (`formation request list --since`).

The aide is unchanged: one seat, his, relaying his quoted words to the owning captain in any
division.

## 5. Grants and the house file

**A chief settles inside its reach.** Today a chief's rank grants cover every workspace in the
room (`scope_workspace`, `crates/formation-core/src/app/grant/rule.rs`). With two chiefs, a
grant to the rank `chief` would give each of them every workspace. The change: a chief's reach
is the set of workspaces staffed beneath it. The shift chief's reach stays the room, including
workspaces nobody is staffed in.

| Grant | Reaches |
|---|---|
| To rank `chief`, workspace `all` | Every chief, each inside its own reach |
| To rank `chief`, one workspace | The division chief whose reach holds it, and the shift chief |
| To seat `0-chief` | The shift chief alone. A day grant of the `operator` class to the chief is this kind and stays with it |
| To seat `0-chief-<division>` | That division chief, inside its reach |
| Catalog default `staffing` | Every chief, for reinforcements inside its reach |
| To rank `captain` and below | Unchanged |

`formation grant list --seat <division chief>` then shows its reach where it shows `all` today.

**The house file.** One room has one house catalog, loaded once by the shift chief. Its format
does not change. The house file records standing divisions the way it records aliases: a name
and its workspaces. With standing division names, a standing grant can name
`0-chief-<division>`. Each seat reads its rules with `formation rule list --seat`, as today.

**Day grants** are entered as today, on the admiral's words, by the seat he tells.

**The card.** A chief's seat card gains one line, `commands:`, listing its division's
workspaces, or `the shift` for the shift chief.

## 6. Requests

### 6.1 Inside a division

A captain's request goes to its division chief. That chief settles it under a grant, asks one
of its advisors, or passes it to its parent with one recommendation. The shift chief does the
same, and its pass reaches the admiral. The router does this today when each seat names its
parent ([routing table](../delegated-authority/2_design.md#request-routing-table)). In a roster
with several chiefs, a captain, advisor or aide with no `reports_to` is refused as
`chief_ambiguous`, so every seat in a divided shift names its parent.

### 6.2 Across two divisions

Two different things cross a division line.

| What crosses | Path |
|---|---|
| An ask for work: one workspace needs another to do something | Unchanged, and no chief is in it. A task in the workspace that must act, and one message from captain to captain |
| A decision that binds workspaces in two divisions | A request that names every workspace it binds. It is settled by the lowest chief whose reach covers all of them |

A request has one workspace today (`Request.workspace`,
`crates/formation-store/src/contract/request.rs`). It gains the list of workspaces it binds:
`--binds <workspace>`, repeated, defaulting to the asker's own. `request settle` then needs a
covering grant in every bound workspace. A division chief has none outside its reach, so its
settle is refused as it is today for an uncovered class, and it passes the request up. A
ruling across divisions is therefore the shift chief's under a grant, or the admiral's.

### 6.3 A settlement reaches everyone it binds

Today a settlement mails the asker. The chief then tells every other unit by hand, which is
where the eight messages went. The change: `request settle` mails the asker and the captain of
every bound workspace, from the one record. The envelope carries the request id, so nobody
retypes an id.

### 6.4 Opening reads the rulings first

A captain raised a decision the admiral had already made, because the answer was queued behind
its own turn. The change: `request open` on a `--record` that already has a settlement is
refused with `ruling_exists` and prints that settlement. `--after <request>` opens it anyway,
as a follow-up to the ruling. This catches only a crossing on the same record.

### 6.5 Carry-over

`formation request carry` gives a request whose holder is missing from the new roster to the
first chief in roster order (`crates/formation-core/src/app/request/change.rs`). It becomes
the shift chief.

## 7. One room

A shift is one room whatever its size, and divisions live inside it. A request's id names its
room and a request cannot pass between rooms. Grants, the roster and the admiral's queue are
per room. A room per division would give him one queue per division and leave a ruling across
divisions with no record to live on.

**Roster.** One roster. `reports_to` already carries the tree, so a seat gains no division
field: a seat's division is its nearest chief. `formation roster show` draws the tree today.
`roster apply` replaces the whole roster, so it has one writer, the shift chief. A division
chief sends a line-up change to the shift chief, which applies it. That is one more message
per reinforcement and is the first thing to change if it binds: an apply limited to the seats
beneath the calling chief.

**Mail.** Who may message whom is a rule per role. A card states the rule for peers and does
not list fifty names.

| Seat | May message |
|---|---|
| Shift chief | The admiral's seat, the aide, division chiefs, its advisors, specialists |
| Division chief | Its parent chief, its captains, its advisors, other division chiefs, specialists |
| Captain | Its chief, its own unit, any captain for a cross-workspace ask, specialists |
| Advisor | Its chief |

**Watches.** Unchanged. A room has one reader with standbys, and each attention-owning captain
registers its unit's watches. Closing one division pauses or removes that division's watches.
Only the shift's close runs `formation watch stop`.

**Records.**

| Seat | Record | Filed by |
|---|---|---|
| Shift chief | Its shift record, as today | Itself |
| Division chief | An orchestration record titled with its division and units | The shift chief, before the start |
| Captain | Its assignment, as today | Its division chief, before the start |
| Advisor | Its advisor record, as today | The chief that starts it |

**Scribe.** One Scribe group per shift. A division is not a Scribe group.

## 8. Start and close-out

**Start.** The shift chief reads the order, settles the segmentation (§3) and writes the whole
roster, every planned seat included, before any seat starts. It applies the roster, loads the
house catalog, files each division chief's record and starts the division chiefs. Each
division chief files its captains' assignments, starts them, and reports once to the shift
chief. The shift chief reports once to the admiral: who started, on which model, what carried
over and what waits for him.

The roster's `reports_to` is the reporting line. Which session started a seat is a host fact.
On a host where a child cannot run a larger model than its parent, a division chief cannot
start a captain ordered on a larger model than its own. The shift chief or the admiral starts
that captain, and it still reports to its division chief.

**Close-out.** `formation-complete` closes what the chat it is typed in commands: the shift in
the shift chief's chat, one division in a division chief's, one unit in a captain's.

| Step | Division chief | Shift chief |
|---|---|---|
| Stop new work | Tells its captains to close; pauses or removes its division's watches | Tells division chiefs to close; runs `formation watch stop` |
| Held gates, boards, overnight residents | Its captains do these as today. It collects what needs the admiral into one request for the division, in place of one question per workspace | Presents those requests in the waiting list |
| Record | Writes its summary with its division's measures and moves its record to review once its captains report review | The same for the shift, once every division chief reports review |
| Room | — | Asks which day grants to keep, closes the Scribe group and the roster |

The measures close-out already takes are taken per division: requests settled and passed at
each tier, and how many passed up could have been settled lower.

## 9. No role is bound to a model

**The rule.** A role names a duty. The model and effort of a seat are a choice made for that
seat and recorded on the roster as what it actually runs. Nothing refuses a seat, renames it
or changes its rank because of its model.

**Where a seat's model comes from**, first match wins:

1. The admiral's words in the order.
2. The house file's line-up for that role.
3. The skill's line-up example for that host.

The start report names each seat's model and which of the three it came from. When the host
cannot give the model that was named, the chief reports the gap before it staffs the seat, as
the Codex reference says today, and substitutes nothing.

This reads "suggestion" as: what a chief falls back on when nobody chose, and never a rule
another rule depends on. The other reading is that an unnamed seat inherits its starter's
model. That would put the shift's most expensive model on its cheapest duty, so this design
does not take it.

**A model list no longer selects ranks.** Today the house reads a model in a unit's list as a
rank: one model named in a duo means a sergeant, and the sentry is always one model. With no
role bound to a model, the list is keyed by role:
`duo scribe (captain <model>:<effort>, sergeant <model>:<effort>)`. A unit whose line-up
departs from its definition says so in roles.

**Every place that reads a model as a rule today.**

| Place | Says today | Becomes |
|---|---|---|
| `assets/units.yaml`, header | Ranks fix a session's model and effort, not its duty | A rank names a duty |
| `assets/units.yaml`, `claude_model` and `claude_effort` on chief, aide, specialist, captain, lieutenant, sergeant and sentry | One model and effort per rank | Removed from the rank definitions. One block, `line_up_example`, holds them, marked as an example |
| `assets/units.yaml`, sentry comment | Always one model; another model named in a duo means a sergeant | Removed |
| `assets/units.yaml`, advisor comment | The model is a house choice | Removed. Every seat's model is the order's or the house's |
| `references/provider-claude.md`, table "Claude default" | A model and effort per rank | Titled as an example line-up |
| `references/provider-claude.md`, the line after the table | A named model in a duo selects a sergeant; keep one model for a sentry | Removed |
| `references/provider-claude.md`, "a child cannot exceed its parent's model or starting effort" | A host limit | Stays. It is about the starting session, not the role |
| `references/provider-codex.md`, table of rank, model and effort | Defaults when staffing | Titled as an example line-up |
| `references/provider-codex.md`, "resolve the rank to an available model ID" and "ranks without a listed default inherit" | The rank picks the model | Resolve the model named for the seat; report a gap |
| `references/provider-antigravity.md` | Names no model | Unchanged |
| `references/role-captain.md`, "a rank is a model, not a duty" and "order a lieutenant when work needs the big model" | The lieutenant is defined by its model | A lieutenant takes one heavy order in its own worktree, which is the duty the units reference already gives it |
| `references/role-advisor.md`, "model choice stays a house rule" | A pointer to the house | Removed |
| `references/units.md`, "the provider reference sets the … model choices" | The provider reference decides | The provider reference gives examples |
| `evals/cases.md`, the case that expects a sentry on one named model | A model as the expected result | The sentry runs the model the order or house names |
| `docs/design/0-formation/2_design.md`, the rank table's model column and the specialist's model | A model per rank | The column is headed as an example, with a pointer here |
| `docs/design/0-formation/1_overview.md`, decided item 4 and rules 2, 8 and 9 | Captains run one model at one effort; the manager is the most expensive model; the watcher runs the cheapest; no weaker model in the middle | Item 4 is superseded by this design. The rules keep their purpose as advice to whoever picks models: cheapest that does the duty, and no seat that filters for a stronger one. No command and no role file enforces them |
| The roster's `model` and `effort` fields | Optional strings, recorded and never checked | Stay. They record what the seat runs |
| Rust sources outside tests | Name no model | Unchanged |
| Example output in the roster, terminal-output and role-reference designs | Model names in sample tables | Stay. They are samples |
| The house file, in the operator's own repository: its table of model and effort per seat | A model per seat | His line-up, read at step 2 above |
| The house file: one model for the chief and another writes every design | Binds two roles to two models | His to keep as his line-up or drop. Under this design the skill reads them as his choices for those seats and enforces nothing |
| The house file: a model list after a unit selects ranks, and the sentry is always one model | A model implies a rank | Replaced by the role-keyed list above, if he applies it |
| The house file: a chief below a named model does not staff a captain | A model gates a duty | Dropped, or kept as his own instruction. The host limit on a child's model still applies where the host has one |

The house file is the operator's own and changes only by his diff.

A record's crew still follows the model the seat actually runs. That is a fact about the seat
and not a binding of the role.

## 10. The need behind each part

| Part | Observed need | Untried |
|---|---|---|
| Numbered advisors, addressed by role | One shift ran three advisor seats. The role files name one fixed seat | Nothing; the shift did it by hand |
| The round as a named procedure | Four rounds in one shift, rules retyped each time, one contradiction | A round of three or more |
| Divisions as a chief's subtree | The operator's direction; the chief's estimate of its own span; the router already passes from a chief to a chief above it | Any shift with two chiefs. The estimate of eight comes from one shift of five |
| One seat brings things to the admiral | He read one relay per event | Whether a waiting list read at each wake is enough for him between asks |
| A chief settles inside its reach | None observed. Without it, a rank grant to `chief` gives every division chief every workspace | All of it |
| A request names what it binds; a settlement mails every bound captain | One ruling, eight messages | Whether captains act on a settlement envelope as they do on a chief's message |
| Opening reads the rulings first | One crossing | It catches only the same record. The crossing seen was on one record |
| Carry-over to the shift chief | None observed. With two chiefs the holder would depend on roster order | All of it |
| No role bound to a model | The operator's direction | A shift staffed from a role-keyed order |

Three observations get no mechanism here. A retyped id is helped only where a record replaces
a message (§6.3). A compacted chief already keeps its rulings as settled requests, and this
design moves more rulings into requests. Nothing here tells a sender that a queued message was
read; the native channels report nothing, and Formation mail reports delivery through
`formation mail who`.

## 11. Delivery

Four stages. Each is usable alone.

| # | Stage | Kind |
|---|---|---|
| 1 | Advisors by number and by role, and the round, in the role files and unit definitions | Skill text |
| 2 | No role bound to a model: the table in §9, applied | Skill text and docs |
| 3 | Divisions: the order, names, the chief's role file for both positions, start and close-out; with the two guards, a chief's reach and the admiral's mailbox | Skill text, `grant/rule.rs`, `mail/send.rs` |
| 4 | Requests that bind several workspaces, settlement mail, `ruling_exists`, carry-over | `request/`, the routing table and its golden |

Stage 3 is judged on the first shift with two divisions, from figures close-out already takes:
requests settled and passed at each tier, messages a chief sent per ruling that bound more than
one unit, crossings, and how many relays the admiral read.

## 12. Alternatives rejected

| Alternative | Why not |
|---|---|
| A room per division | A request cannot leave its room, so a ruling across divisions has no record, and the admiral gets one queue per division |
| A new rank above the chief | The router and the role file already work for a chief above a chief. A second role would restate the first |
| Peer chiefs with nothing above them | The admiral would hear from every chief, and a ruling across divisions would have no seat below him |
| A division field on each seat | `reports_to` already says it. Two fields could disagree |
| A relay seat between the chief and the captains | It settles nothing, and the project design rejected it once |
| Advisors named by subject | That is a specialist |
| An unnamed seat inherits its starter's model | The most expensive model would fill the cheapest duty |
| A lock that enforces a round's independence | Every seat runs as one user on one disk. A lock would be a claim the system cannot keep |

## 13. Concerns & Honest Limitations

- **One shift is the whole evidence.** It had one chief and five captains. Every number here,
  the span above all, is an estimate from it.
- **Two seats now stand between a captain and the admiral.** A blocking request crosses both
  before he sees it. The request itself is not reworded, but each pass waits for a chief's
  turn.
- **A division chief is a middle seat with no fixed model.** §3 gives the two things that
  stand in for it. Neither stops a weak chief from settling badly under a grant it holds.
- **The shift chief is still one seat.** It holds every cross-division ruling, the roster and
  the admiral's queue. At eight division chiefs it is where this design's chief was at five
  captains.
- **A round's independence rests on the seats following the rule.** The record that names the
  writer, the commit, is public.
- **`ruling_exists` is narrow.** A ruling filed against another record, or made in a chat and
  not yet recorded, is not seen.
- **Role-keyed orders are longer to type** than a list of models.

Not checked:

- Whether the desktop app runs fifty sessions on one machine, and how many sessions one session
  may start.
- Whether a division chief that another seat started can start its own captains after its
  first turn. The Claude reference says a turn another session began may need the admiral to
  approve the start.
- How the room's store behaves with a hundred seats writing mail, and how one watch reader
  behaves with a hundred probes. The reader runs each probe on its own thread
  (`crates/formation-core/src/app/watch/reader.rs`); nothing was measured.
- A Scribe group with that many members.
- Every caller of `scope_workspace`. The grant views that print `applies_in` would change with
  it, and they were read only in the delegated-authority design.
- The command line itself with a two-chief roster. The routing claims in §6.1 rest on the
  routing table and its golden test, which were read and not run.

## Task References

No public issue or pull request is cited.
