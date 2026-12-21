---
title: Formation — Scale design
owner: claude
created_date: 2026-12-10
updated_date: 2026-12-21
last_validated: 2026-12-10
status: Deprecated
feature: formation-scale
doc_role: design
type: design
summary: How a shift staffs several advisors and runs a design round, how captains are segmented into divisions under peer chiefs that each talk to the admiral, how grants, requests, mail, watches and close-out work across divisions, and every place that ties a role to a model today.
tags: [formation-scale]
paths: ["plugin/skills/formation/**", "crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**", "crates/formation-core/src/app/mail/**"]
related_features: [0-formation, roster, delegated-authority, shift-messaging, watch, role-reference]
related_artifacts: []
---

# Formation — Scale design

The operator approved this design on 2026-12-10. Parts of it are built. Stage 1, advisors by
number and the design round (§1-§2), and stage 2, no role bound to a model (§9), are in the
skill and docs. Stage 3 is built: its division skill text (§3, §4, §7 and §8) and its code, the
chief's reach in grants (§5), the `commands:` line on a chief's card (§5), and the `CHIEF`
column and `--chief` filter on the request list (§4). Stage 4 is built: `request open --binds`,
settle coverage in every bound workspace, the cross-division path in the skill (§6.2),
settlement mail to each joined recipient (§6.3), `ruling_exists` with `--after` on open (§6.4), and
carry-over to the asker's division chief or the admiral (§6.5). Not built: the house file's
standing division names (§5, the operator's file) and the chief-scoped roster apply (§7).
The front door past the span of chiefs (§4) is not built either (see the
[overview's map](1_overview.md#3-at-a-glance)). It covers advisors
beyond one, chiefs beyond one, what changes in the room when a shift has divisions, and the
separation of role from model. It leaves the request commands, the grant catalog and the roster
format as they are except where a section names a change. The terms are in the
[overview](1_overview.md#2-core-concepts).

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
| A design the admiral wants several drafts of | A round (§2) |
| An ask from a chief that has no advisor | It starts one, or asks another chief to route the ask to one of its own |

A subject that several units keep asking about is a specialist's, as today. An advisor is not
tied to a subject.

## 2. A design round

A round gives one design task to two or more advisors. Each writes alone. The chief reads every
draft in full, chooses one, and folds in the best of the others. The admiral approves or sends
that document back. The admiral orders a round; a chief does not start one on its own, because
it costs the design once per advisor.

The round's rules go into the advisor's and the chief's role files once, under the name
"round". The chief's order is then one line: the task, the word round and a letter.

| Step | Rule |
|---|---|
| The brief | The task's description and acceptance criteria are the whole brief. The order adds a letter and nothing else |
| A later addition | Goes to every advisor in the round at once, in the same words |
| Where each writes | Its own worktree and its own branch, `design/<task>-<letter>`, as a draft pull request whose title and body name no seat and no model |
| What each may read | The task, the code, and its own earlier work. Not another letter's branch, worktree or pull request, and not comments on the task about the round |
| Where it reports | The pull request number goes to the chief by message. Nothing about the design is written on the task until the chief has picked a document |
| When the chief compares | Once every letter answers the same questions. If an addition reached one letter late, the chief waits for it |
| What the admiral sees | One request of class `design`, with two options: approve the document chosen by the chief or send it back. The request says if the chief runs on the same model as any writer in the round |
| How the chief compares | The chief reads every draft in full, chooses one, and folds in the best of the others. The chief opens one request for the admiral to approve that document or send it back, and discloses any shared model |
| After the pick | The document the admiral approves goes to that repository's captain to land. Each other draft is closed with one line naming what the chief folded in from it. The advisors may then read each other's drafts |

The request always has the same two options, so a round has no limit on the number of drafts.

**What keeps the drafts independent** is that advisors cannot message each other and the rules
above. Nothing locks it. Every seat runs as the same user and can read every worktree on the
disk. A commit trailer and the `owner` line of a design doc name the model family, so a round
between two models is not blind to anyone who reads the commits. The request says if the chief
runs on the same model as any writer in the round.

## 3. Divisions

**Shape.** A division is a chief and the captains under it. Chiefs are peers. None reports to
another, and each reports to the admiral, as the one chief does today. There is no new rank and
no new role in the roster: every chief has role `chief` and reads the chief's role file.

**When.** A shift whose direct reports fit inside one chief's span has one chief and no divisions,
and nothing in this section applies to it. The span is a house number. Where the house gives
none it is eight direct reports, counting captains and advisors. Passing the span leads to a
proposal to split; it is not a limit on advisors or chiefs. Eight captains and one advisor make
nine direct reports, so the chief proposes a split whether the advisor is planned at the start
or added mid-shift. The one shift measured ran five captains with errors that came from relay
volume, and its chief put the limit nearer eight.

**By what.** By subject. Workspaces that send each other work, or that one ruling tends to
bind together, share a division. The ruling that took eight messages bound four repositories
that adopt the same standards. Had those been one division, it would have been settled by
their chief and never crossed. A workspace is in exactly one division. Provider, host and unit
size do not decide a division.

**Who decides.**

| Source | What happens |
|---|---|
| The order names divisions | The chief that received the order staffs them as named |
| The order names none, and the house file records standing divisions | It applies the house's |
| Neither, and the chief's direct reports exceed the span | It proposes a segmentation in its first reply and staffs on the admiral's answer |
| Mid-shift, a chief's direct reports pass the span | It says so once, with a proposed split. Adding a chief is the admiral's: the `staffing` class covers a rank inside a unit, not a chief |

**The order.** `formation core: squad orbit, solo scribe; web: duo site, solo docs` names two
divisions. `formation add solo canon to core` adds a unit to one. An order with no division
names reads as it does today.

**Names.** A division name is at most eight lowercase letters or digits.

| Seat | Name |
|---|---|
| The chief of a shift with no divisions | `0-chief`, as today |
| A division's chief | `0-chief-<division>` |
| Advisor | `0-advisor-<n>` |
| Aide, captains and the seats under them, specialists | Unchanged. A workspace is in one division, so a captain's name needs no division |

**What a chief commands** is its own division and nothing else: everything the chief's role
file says today, inside its reach (§5). It staffs its captains and its advisors, keeps one
attention owner per workspace, reads its division's merged pull requests about every two
hours, and holds its captains' requests first. Nothing passes through two chiefs, so each
chief stands where today's one chief stands.

**One chief keeps the room.** A room has work that belongs to no division. It is a duty of one
named chief, the opening chief, and gives that chief no say over the others.

| Room duty | Who | Why one seat |
|---|---|---|
| Receives the formation order, settles the segmentation, starts the other chiefs | The opening chief: the session the admiral typed the order in | The order arrives in one chat |
| Opens the Scribe group and the room, applies the roster, loads the house catalog, carries open requests over | The opening chief | `roster apply` and `house load` each replace the whole of what they load, so each has one writer |
| Starts the aide and any specialist | The opening chief | They serve the shift, not a division |
| Closes the room | The opening chief, once every chief reports its division closed (§8) | One command closes the group, the roster and the watch reader |

The room already records which seat applied its roster, so the opening chief is on record
without a new field. The other chiefs do not report to it, it holds none of their requests,
and it commands its own division like any other chief.

The room enforces the duty. Replacing an applied roster, `house load`, `grant revoke`,
`roster close` and `request carry` refuse every caller but the admiral and the opening chief
with `opening_chief_required`. The opening chief is a joined seat on the current roster with
role `chief`: the recorded applier while it is still such a chief, otherwise the roster's sole
chief. With several chiefs and no such record, only the admiral holds the room. `request carry`
also needs that standing in the room it carries from, judged there by its own records. In a
session, each room checks its local binding for that room's opening-chief seat; one session may
hold seats with different names in the two rooms. A valid nonreserved `--as <seat>` inside a
session does not replace those bindings. An invalid seat name or `--as admiral` is refused
during argument validation before room authority is checked. From a terminal, the admiral may
carry; headlessly, with no session, `--as <seat>` names the caller judged in each room and must
name the opening chief joined to both. A refusal from the earlier room names nothing from it.
The first roster of a new room may be applied by anyone; it is what puts a chief on record.

## 4. Who the admiral hears from

Every chief. Each talks to him directly: it mails his seat, passes requests to him, and
presents its own part of his queue. This is what the one chief does today, and the code
already lets any seat with role `chief` mail him
(`only_the_chief`, `crates/formation-core/src/app/mail/send.rs`). He may also type in any
chat, and that seat answers him there.

**His single view is a command, not a seat.** `formation request list --waiting admiral` lists
every request in the room that waits on him, from every division.

| | Today | With several chiefs |
|---|---|---|
| Rows | Every request whose holder is the admiral | The same, across all divisions |
| Columns | `ID`, `STATE`, `HOLDER`, `CLASS`, `ASK`, `OPTIONS`, `RECOMMEND`, `SETTLED BY`, `CHOICE`, `GRANT`, `LIMIT` | Adds `CHIEF` after `HOLDER`: the chief of the asker's division, read from the roster. It tells him whose chat holds the context |
| Filter | `--waiting <seat|admiral>`, `--settled-by <seat>`, `--since <RFC 3339 time>` | Adds `--chief <seat>`, so a chief presents its own part and nothing else |
| Order | As today | Blocking requests first |

The list has eleven columns before width-based omissions; `ASK` and `LIMIT` can be truncated
to fit. `CHIEF` appears only when the roster has more than one chief. It needs no stored field:
a request already names its asker, and the roster names the asker's chief. The column, the
`--chief` filter and the blocking-first order are built (`crates/formation-core/src/app/request/list.rs`;
[usage](../../../usage.md)). The skill text for how a chief presents its part is built in
`role-chief.md` (stage 3c). Without
`--settled-by`, `--since` filters request activity at or after the time, including advice. Pair
it with `--settled-by <seat>` to filter that seat's settlements from that time.

**What keeps his reading down** with several chiefs talking to him:

- A chief brings him requests, not relays. An event that needs nothing from him goes on the
  chief's record.
- Each chief presents its part of the queue at its wake and at the end of a turn he is in, and
  announces a blocking request once. Both are a chief's duties today.
- Between asks, his view of the shift is the list above and the admiral's settlements since he
  last looked (`formation request list --settled-by admiral --since <RFC 3339 time>`).

The aide is unchanged: one seat, his, relaying his quoted words to the owning captain in any
division.

### Past the span of chiefs

Several peer chiefs is still echelon 4, commanded. In the constellation
[glossary](https://github.com/constellation-works/constellation/blob/agent-main/docs/domain/glossary.md)'s terms an echelon counts how deep the chain of command is, not how wide: one
chief or seven at the command layer is the same echelon. The admiral still talks to each chief
and each advisor separately and integrates them himself.

This design widens echelon 4 and stops there. The limit it leaves is the admiral: how many
chiefs and advisors one operator can talk to. Past that limit the next step is echelon 5,
fronted. A front door is one seat that integrates the chiefs and the advisors, briefs him,
carries his words and holds the decisions he has delegated. It is not a chief above chiefs. It
commands nobody, and the chiefs keep their divisions and their grants. What moves to it is the
admiral's side of the conversation.

**The trigger** is the glossary's promotion test: move up when the added scale is worth more
than the added coordination, selection and error cost. Close-out gives the figures to read it
from: how many chiefs and advisors talked to him in the shift, how many requests waited on him
and for how long, and how many bound more than one division (§8).

**The evidence so far** is one shift. Its one chief doubled as the front door, which is what
the glossary says a chief does at echelon 4. It routed three advisors and five captains and
judged design rounds, and that doubling was most of its load. With peer chiefs each chief
fronts its own division, and the integration across chiefs and advisors falls to the admiral.

This design does not build the front door. It leaves nothing in its way: requests are records
and his queue is a command, so a front door would read the list he reads.

## 5. Grants and the house file

**A chief settles inside its reach. This is built.** Without it, a grant to the rank `chief`
would give each of two chiefs the other's workspaces. `reach` in
`crates/formation-core/src/app/grant/rule.rs` returns `Reach::Room` for a room's only chief,
and for a chief in a room with several it returns `Reach::Division`: the workspaces of the
seats whose `reports_to` chain leads to it (the shared roster `chain` walk stops on a
loop; a literal `all` workspace is never part of it). `effective_for_seat` builds a chief's
rows from that set, and `evaluate_one`, which `grant check` and the filtered `grant list` use,
returns nothing outside it. `holds_catalog_default` and `grant_matches` confine catalog
defaults and rank grants to `Reach::covers`. The tests are in
`crates/formation-core/src/app/grant/tests/grant.rs`, from
`a_chief_in_a_divided_room_settles_only_inside_its_reach`, and
[usage](../../../usage.md) describes it to the admiral. The table below is the behavior, as built.

| Grant | Reaches |
|---|---|
| To rank `chief`, workspace `all` | Every chief, each inside its own reach |
| To rank `chief`, one workspace | The chief whose division holds it |
| To seat `0-chief-<division>` | That chief, inside its reach |
| Catalog default `staffing` | Every chief, for reinforcements inside its reach |
| To rank `captain` and below | Unchanged |

No chief reaches a workspace nobody is staffed in. A decision there is the admiral's.

A grant made to the seat `0-chief` reaches nobody in a divided shift, because no seat has that
name. A day grant the admiral gives "the chief" there names a chief, or the rank.

`formation grant list --seat <chief>` shows the chief's reach where it shows `all` for a room's
only chief. This is built: `effective_for_seat` enumerates `Reach::Division`.

**Not built:** standing division names in the house file. That is house-file work, and the
house file is the operator's. The day-grant rule is skill text in `role-chief.md`: a day grant
to "the chief" names a chief or the rank. The skill does not resolve "the chief" itself.

**The house file.** One room has one house catalog, loaded once by the opening chief. Its
format does not change. The house file records standing divisions the way it records aliases:
a name and its workspaces. With standing division names, a standing grant can name
`0-chief-<division>`. Each seat reads its rules with `formation rule list --seat`, as today.

**Day grants** are entered as today, on the admiral's words, by the seat he tells.

**The card.** A chief's seat card carries one line, `commands:`, listing its division's
workspaces. This is built (`commands` in `crates/formation-core/src/app/card/show.rs`).

## 6. Requests

### 6.1 Inside a division

A captain's request goes to its chief. The chief settles it under a grant, asks one of its
advisors, or passes it to the admiral with one recommendation. The router does this today when
each seat names its parent
([routing table](../../delegated-authority/2_design.md#request-routing-table)). In a roster with
several chiefs, a captain, advisor or aide with no `reports_to` is refused as
`chief_ambiguous`, so every such seat in a divided shift names its chief.

### 6.2 Across two divisions

Two different things cross a division line.

| What crosses | Path |
|---|---|
| An ask for work: one workspace needs another to do something | Unchanged, and no chief is in it. A task in the workspace that must act, and one message from captain to captain |
| A decision that binds workspaces in two divisions | The admiral settles it |

**Why the admiral and not the two chiefs.** A ruling that binds two divisions has to be one
answer. No chief holds authority in both, so the chiefs could only reach it by agreeing in
mail, and a message is a request and never an approval. Two chiefs each settling their half
would be two settlements that can differ. Divisions are drawn by subject so that such rulings
are rare, and the one seen this shift was the admiral's own.

A request has a workspace (`Request.workspace`,
`crates/formation-store/src/contract/request.rs`) and the list of workspaces it binds
(`Request.binds`, built in stage 4a): `--binds <workspace>`, repeated, defaulting to the
request's target workspace. The path below is built, and `role-chief.md` gives it to the chiefs:

1. The request opens to the asker's roster holder: its chief for a captain, advisor or aide, the
   seat it `reports_to` for any other role (so a lieutenant under a captain opens to that
   captain), and for a chief, its configured parent or, with none, the admiral.
   `request settle` needs a covering grant in every bound workspace, inside the settling seat's
   reach; a holder whose grants do not cover them is refused as it is today for an uncovered
   class.
2. Each holder passes the request up its `reports_to` chain: a captain to its chief, and a chief
   to its parent chief or, with no parent, to the admiral. Before the final pass, the holding
   chief asks the chief of each other bound division to `request advise` on it. The command
   appends the recommendation to the record. While the request is open with a non-admiral
   holder, Formation mails that holder; it leaves the request's state and holder unchanged. No
   holder notice is sent for a settled or admiral-held request.
3. The last chief in the chain with no parent passes the request to the admiral. He sees one
   request with each chief's recommendation on it.

Close-out counts these requests. If a shift shows many, the next step is a settle that two
chiefs can complete between them on the record. It is not designed here.

### 6.3 A settlement reaches everyone it binds

Today a settlement mails the asker. The chief then tells every other unit by hand, which is
where the eight messages went. The change: `request settle` mails each joined seat among the
asker, the captain of every bound workspace and the chief of every bound division, from the one
record. The envelope carries the request id, so nobody retypes an id.

**Built.** `request settle` mails each joined seat among the asker, the captain of every bound
workspace and the chief of every bound division once each; an unjoined seat is skipped
(`settlement_recipients` in `crates/formation-core/src/app/request/rule.rs` and
`joined_settlement_recipients` in `crates/formation-core/src/app/request/change.rs`).

### 6.4 Opening reads the rulings first

A captain raised a decision the admiral had already made, because the answer was queued behind
its own turn. The change: `request open` on a `--record` that already has a settlement is
refused with `ruling_exists` and prints that settlement. `--after <request>` opens it anyway,
as a follow-up to the ruling. This catches only a crossing on the same record.

**Built.** `request open` is refused with `ruling_exists` when a request on the same `--record`
is settled now, and the refusal prints the newest such ruling by settlement time. A settlement a
reopen withdrew does not count. `--after <request>` must name the newest standing ruling's
request; another request is refused with `ruling_exists` again, and with no standing ruling
`--after` is refused as `invalid_after`. `--settle` needs `--after` too. The check and the insert
share one write transaction, and the open's audit event records the request `--after` named
(`crates/formation-core/src/app/request/change.rs`).

### 6.5 Carry-over

`formation request carry` gives a request whose holder is missing from the new roster to the
chief of the asker's division in the new roster: the sole chief in a one-chief room, otherwise
the asker itself when it is a chief, otherwise the first chief up its `reports_to` chain. A
request whose asker is gone, or is neither a chief nor under one, goes to the admiral. Chief
order in the roster does not matter.

**Built.** `carry` in `crates/formation-core/src/app/request/change.rs` resolves an orphaned
request's holder through `carried_holder`: if the asker is still on the new roster, it goes to
`rule::chief_of`, which applies the three steps above in that order; if the asker is gone, or is
neither a chief nor under one in the new roster, it goes to `admiral` and enters the admiral's
inbox. `docs/usage.md` and `start.md` describe the behavior.

## 7. One room

A shift is one room whatever its size, and divisions live inside it. A request's id names its
room, and grants, the roster and the admiral's queue are per room. A room per division would
give him one queue per division.

**Roster.** One roster. `reports_to` already carries the divisions, so a seat gains no division
field: a seat's division is its chief. `formation roster show` draws the tree today.
`roster apply` replaces the whole roster, so it has one writer, the opening chief (§3). Another
chief sends a line-up change to the opening chief, which applies it. That is one message per
reinforcement, and it is the one place a chief still goes through another. If it binds, the
change is an apply limited to the seats beneath the calling chief. That limited apply is not
built, and `role-chief.md` routes line-up changes to the opening chief until it is.

**Mail.** Who may message whom is a rule per role. A card states the rule for peers and does
not list fifty names.

| Seat | May message |
|---|---|
| Chief | The admiral's seat, its captains, its advisors, other chiefs, the aide, specialists |
| Captain | Its chief, its own unit, any captain for a cross-workspace ask, specialists |
| Advisor | Its chief |

**Watches.** Unchanged. A room has one reader with standbys, and each attention-owning captain
registers its unit's watches. Closing one division pauses or removes that division's watches.
Only the opening chief's room close runs `formation watch stop`, then removes every watch
before `formation roster close`.

**Records.**

| Seat | Record | Filed by |
|---|---|---|
| Opening chief | Its shift record, as today, which also holds the room's name and roster apply time | Itself |
| Every other chief | An orchestration record titled with its division and units | The opening chief, before the start |
| Captain | Its assignment, as today | Its chief, before the start |
| Advisor | Its advisor record, as today | The chief that starts it |

**Scribe.** One Scribe group per shift. A division is not a Scribe group.

## 8. Start and close-out

**Start.** The opening chief reads the order, settles the segmentation (§3) and writes the
whole roster, every planned seat included, before any seat starts. It applies the roster,
loads the house catalog, files each other chief's record and starts those chiefs. Each chief
files its captains' assignments, starts them, and tells the admiral once who started in its
division, on which model, and what waits for him. The opening chief adds what carried over.

The roster's `reports_to` is the reporting line. Which session started a seat is a host fact.
The opening chief starts the other chiefs and they report to the admiral, not to it. On a host
where a child cannot run a larger model than its parent, a chief cannot start a captain
ordered on a larger model than its own. The admiral, or a chief on a large enough model,
starts that captain, and it still reports to its own chief.

**Close-out.** `formation-complete` closes what the chat it is typed in commands.

| Typed in | Closes |
|---|---|
| A captain's chat | That unit, as today |
| A chief's chat, other than the opening chief's | That division. The room stays open |
| The opening chief's chat | The shift. It relays the admiral's quoted words and where he typed them to every other chief, as a parent relays them today, and closes its own division |

| Step | Each chief | The opening chief, as well |
|---|---|---|
| Stop new work | Tells its captains to close; pauses or removes its division's watches | Once every division's watches are down, runs `formation watch stop` and removes every watch before `formation roster close` |
| Held gates, boards, overnight residents | Its captains do these as today. It collects what needs the admiral into one request for the division, in place of one question per workspace | — |
| Record | Writes its summary with its division's measures and moves its record to review once its captains report review | Does so last, once every chief reports review |
| Room | Tells the opening chief its division is closed | After `formation watch stop`, removes every watch before `formation roster close`, asks which day grants to keep, and closes the Scribe group before the roster |

The measures close-out already takes are taken per division: requests settled and passed, and
how many passed to the admiral could have been settled lower. One is added: how many requests
bound more than one division.

**Built.** The skill carries these steps: `start.md` ("A divided start") and `close-out.md`
("A divided close"). The added measure reads `binds` from `formation request list --json`
(stage 4a).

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
| Divisions under peer chiefs | The operator's direction; the chief's estimate of its own span; what broke first with five captains was every message between units going through one seat | Any shift with two chiefs. The estimate of eight comes from one shift of five |
| The admiral's queue as one command with a `CHIEF` column | He read one relay per event. With several chiefs the list is the only place the whole shift's asks meet | Whether the list is enough for him between asks; how many chiefs he can talk to in a day |
| A chief settles inside its reach | None observed. Without it, a rank grant to `chief` gives every chief every workspace | Built and tested against a fixture roster; untried in a shift with two chiefs |
| The opening chief keeps the room | The roster and the house catalog are each replaced whole, by one caller | Roster changes from another chief going through it |
| A request names what it binds; a settlement mails every joined bound captain | One ruling, eight messages | Whether captains act on a settlement envelope as they do on a chief's message |
| A ruling across divisions is the admiral's | The one such ruling seen was his | How often it happens at fifty captains |
| Opening reads the rulings first | One crossing | It catches only the same record. The crossing seen was on one record |
| Carry-over to the asker's chief | None observed. With two chiefs the holder would depend on roster order | All of it |
| No role bound to a model | The operator's direction | A shift staffed from a role-keyed order |

Three observations get no mechanism here. A retyped id is helped only where a record replaces
a message (§6.3). A compacted chief already keeps its rulings as settled requests, and this
design moves more rulings into requests. Nothing here tells a sender that a queued message was
read; the native channels report nothing, and Formation mail reports delivery through
`formation mail who`.

## 11. Delivery

Four stages. Each is usable alone.

| # | Stage | Kind | Status |
|---|---|---|---|
| 1 | Advisors by number and by role, and the round the chief judges, in the role files and unit definitions | Skill text | Built: `references/role-chief.md` (staffing and the round), `references/role-advisor.md`, `assets/units.yaml` (`0-advisor-{n}`) |
| 2 | No role bound to a model: the table in §9, applied | Skill text and docs | Built: the role-keyed `line_up_example` in `assets/units.yaml`, and the provider references as an example line-up. The "Says today" column of §9 describes the code before this stage |
| 3 | Divisions under peer chiefs: the order, names, the chief's role file, the opening chief's room duties, start and close-out; with a chief's reach, and the `CHIEF` column and filter on the request list | Skill text and code | Built in the skill (stage 3c): `references/units.md` (Divisions), `role-chief.md` (Divisions), `start.md` (A divided start), `close-out.md` (A divided close), `mail.md`, and the `commands:` line in `assets/seat-card.md`. Code built: the chief's reach (`grant/rule.rs`), the `commands:` card line (`card/show.rs`), and the request list's `CHIEF` column and `--chief` filter (`request/list.rs`). Not built: the house-file division names (the operator's file), and the chief-scoped roster apply (§7) |
| 4 | Requests that bind several workspaces, settlement mail, `ruling_exists`, carry-over | `request/`, the routing table and its golden | Built: `request open --binds`, with the `unknown_workspace` refusal, settle coverage in every bound workspace, `binds` in `request show`/JSON and the skill text for §6.2 (stage 4a); settlement mail to each joined recipient (§6.3, stage 4b); `ruling_exists` and `--after` on `request open` (§6.4, stage 4c); and carry-over to the asker's division chief or the admiral (§6.5, stage 4d) |

Stage 3 is judged on the first shift with two divisions, from figures close-out takes:
requests settled and passed per division, requests that bound more than one division,
messages a chief sent per ruling that bound more than one unit, crossings, and how many times
the admiral was brought something that needed nothing from him.

## 12. Alternatives rejected

| Alternative | Why not |
|---|---|
| One chief above the division chiefs, as this design first had it | The operator did not see how one chief could carry every other chief's requests and its own, and would sooner deal with several chiefs. This shift agrees: what broke first with five captains was every message between units going through one seat, and a top chief puts that seat back one level up |
| The chiefs of two divisions settle a ruling that binds both, by agreeing in mail | A message is never an approval, and two settlements can differ. The admiral settles it, with both chiefs' advice on the record (§6.2) |
| A room per division | A request cannot leave its room, so a ruling across divisions has no record, and the admiral gets one queue per division |
| A new rank or role for the chief that keeps the room | The duties are a few commands at start and close. The room already records who applied its roster |
| A division field on each seat | `reports_to` already says it. Two fields could disagree |
| A relay seat between the chief and the captains | It settles nothing, and the project design rejected it once |
| Advisors named by subject | That is a specialist |
| An unnamed seat inherits its starter's model | The most expensive model would fill the cheapest duty |
| A lock that enforces a round's independence | Every seat runs as one user on one disk. A lock would be a claim the system cannot keep |

## 13. Concerns & Honest Limitations

- **One shift is the whole evidence.** It had one chief and five captains. Every number here,
  the span above all, is an estimate from it.
- **The admiral is the only seat above the chiefs.** Everything that crosses divisions and
  needs a decision comes to him, and each chief talks to him. At fifty captains that is about
  seven chiefs. The design gives him one list and cannot shorten it. The step past that is a
  front door, named in §4 and not built.
- **Chiefs can still relay.** The rule that a chief brings requests and not events is skill
  text. Nothing stops a chief from mailing him every event.
- **The opening chief is a single point for the roster.** While it is busy or compacting,
  another chief's reinforcement waits to be applied.
- **A chief has no fixed model.** A weak chief can settle badly under a grant it holds.
- **A round's independence rests on the seats following the rule.** The record that names the
  writer, the commit, is public.
- **`ruling_exists`, once built, is narrow.** A ruling filed against another record, or made in
  a chat and not yet recorded, would not be seen.
- **Role-keyed orders are longer to type** than a list of models.

Not checked:

- Whether the desktop app runs fifty sessions on one machine, and how many sessions one session
  may start.
- Whether a chief that another seat started can start its own captains after its first turn.
  The Claude reference says a turn another session began may need the admiral to approve the
  start.
- How the room's store behaves with a hundred seats writing mail, and how one watch reader
  behaves with a hundred probes. The reader runs each probe on its own thread
  (`crates/formation-core/src/app/watch/reader.rs`); nothing was measured.
- A Scribe group with that many members.
- Whether a shift with two chiefs reads the grant views as intended. The reach is tested
  against a fixture roster (`divided_roster` in `crates/formation-core/src/app/grant/tests/grant.rs`)
  and has not run in a live shift.
- The command line itself with a two-chief roster. The routing claims in §6.1 rest on the
  routing table and its golden test, which were read and not run.
- Whether `request advise` accepts a chief that does not hold the request. The code does not
  check the holder (`advise` in `crates/formation-core/src/app/request/change.rs`), so §6.2
  step 2 is accepted as written. Only a shift with two chiefs would show whether it works.

## Task References

No public issue or pull request is cited.
