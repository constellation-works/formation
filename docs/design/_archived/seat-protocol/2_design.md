---
title: Formation — Seat protocol design
owner: claude
created_date: 2026-12-08
updated_date: 2026-12-19
last_validated: 2026-12-08
status: Deprecated
feature: seat-protocol
doc_role: design
type: design
summary: The three directions, one class vocabulary with the table from Orbit's rights, the route record, the protocol document a tracker loads, what moves out of Orbit and what it keeps, the four renames and the stages.
tags: [seat-protocol]
paths: ["crates/formation-core/src/app/grant/**", "crates/formation-core/src/app/request/**"]
related_features: [delegated-authority, rule-catalog, seat-home, roster]
related_artifacts: []
---

# Formation — Seat protocol design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

This doc proposes the protocol Formation owns, the document a tracker loads, and the order in which Orbit's tables move. It designs no change to how a tracker records a decision, holds a call or checks a caller. Orbit's documents are cited by their path in Orbit's repository. They were read at Orbit's integration branch on 2026-12-08. Two code lists were read as well: Orbit's `ResidentRight::ALL` and Formation's class `CATALOG` ([§2](#2-one-vocabulary-for-authority)).

**The recommendation in one paragraph.** Authority gets one word, the class, and a tracker's rights become classes. Who answers a decision is decided by two facts about the answer: the class it needs and what it costs to undo. The house catalog gains one record, the **route**, which says what must happen before an answer stands. Formation exports classes, standing holders and routes as one **protocol document**. The operator loads it into the tracker, which from then on reads its own stored copy. No stage that moves a table changes an outcome. Where a session and a resident are treated differently today, each difference is closed by a later stage that the operator approves by itself.

## 1. Three directions

| Direction | Travels | Carries | Ends when |
| --- | --- | --- | --- |
| **Escalate** | Up one layer: worker to captain, captain to chief, chief to admiral | A question with options and one recommendation | A seat that holds the class settles it, or it reaches the admiral |
| **Relay** | Down, from the admiral through any seat | His words, quoted, with the chat and time | The seat it was meant for has recorded it |
| **Consult** | Sideways, between seats of one layer | A question or a held call, and what the reader checked | A reader or a panel has answered, or the wait ran out and it escalates |

Rules that hold for every seat, however it is filled:

- **Up or not at all.** A question moves toward the admiral and never away. A seat that declines one sends it up. It is never reopened for a different reader of the same layer.
- **Nobody settles their own question,** unless the answer costs nothing to undo. Then it stands at once and is listed for the layer above to veto.
- **A reader says what it read.** A peer's answer names the records it opened and what each confirmed. An answer without that is refused. This cannot prove the read; it makes a rubber stamp visible.
- **A reader may raise and never lower.** It may say a question is of a stricter class or costs more to undo than labelled, and the question moves up with that verdict.
- **A peer's answer is never the admiral's.** It is recorded as the answering seat's. Nothing that requires the admiral's answer accepts it.
- **A relay quotes and names itself.** The record holds his words, where he said them and which seat carried them. A relay widens no authority in a tracker ([§7](#7-a-session-or-a-resident-alike)).
- **A seat is known to its peers by its seat name.** Not by the model, the provider or the session behind it.
- **Advice is not consult.** The advisor, a specialist and the aide sit off the chain. They recommend, and their recommendation settles nothing.

**Consult has two forms.** A **reader** is one peer: the group's leader where it has one, any other seat when the asker is the leader. A **quorum** is a panel of every seat in the group but the asker, with sealed ballots and at least three seats; a smaller group escalates. The leader votes like the others. A **consult group** is the seats that read each other. Today that is the captains of one tracker host.

Where each direction exists today:

| | Seats filled by sessions (Formation) | Seats filled by residents (Orbit) |
| --- | --- | --- |
| Escalate | `request open` and `request pass`, through the chief | To the operator's queue, built. From a run to its workspace's seat, approved and not built |
| Relay | `request settle --admiral --source`; a relayed day grant, marked `self-entered` | The chief's relay to a resident; a relayed grant becomes a request only the admiral answers |
| Consult | None. `request advise` is advice | Reader, quorum, dispute and election, built and in shadow |

The Orbit column is from its design documents, not from a run.

## 2. One vocabulary for authority

**A class is the only word for authority.** Formation's catalog already names the classes ([authority reference](../../../../plugin/skills/formation/references/authority.md)). A tracker's rights are groups of its own operations, and each group falls under a class. The tracker declares, for each operation it governs, the class that operation needs. A seat that holds the class in a workspace may reach the operation there.

| Orbit right | What it reaches in Orbit | Class | Note |
| --- | --- | --- | --- |
| `dispatch` | Ship named tasks; move a task to in-progress; bind and settle a drain claim | `ship` | |
| `dispatch` | Requeue a blocked task; run the pilot again | `repair` | The one right that spans two classes. The split is by operation |
| `promote` | Move a proposal to the backlog; file a task as backlog | `ship` | The "approve" half of `ship` |
| `promote_held` | Approve a held proposal that has a clean pilot | `ship` | Orbit keeps its conditions in code. Kept apart from `promote` by a route, if the operator wants it ([§4](#4-the-route)) |
| `merge` | Land a reviewed pull request; mark the task done | `land` | |
| `refresh` | Merge the base branch into a held pull request's head | `repair` | |
| `recover` | Resume a held delivery; free an abandoned claim | `repair` | |
| `config` | Set one configuration key of a workspace | `direction` | With the limit Formation already uses for the chief: a setting inside one workspace that a later change can undo |
| `auto_task` | Add or edit a scheduled task definition | `operator` | Read as the "routine change" the class covers |
| `plugin_upgrade` | Nothing yet | `operator` | "Plugin installation" |
| `drain` | Start, stop or resize a drain | `operator` | "Starting a drain" |
| `jobs` | Run a catalog job; cancel a run | `operator` | Reasons below |
| `answer_triage` | Answer a low-risk triage request with its recommended answer | **None** | Not authority. It is a position, the reader, which the route gives ([§3](#3-which-seat-answers)). What the answer may do is bounded by the class of the option |

The eleven rights above are Orbit's `ResidentRight::ALL` (`crates/orbit-types/src/workflow/resident/mandate.rs`), checked name by name. Two more are designed in Orbit and not in that list:

| Designed right | From | Class |
| --- | --- | --- |
| `drain`: start, stop or resize a drain | `resident-consensus/2_design.md` §12 | `operator`, which names "starting a drain" |
| `answer`: answer any request routed to the seat | `decision-routing.md` §3.4 | **None**, as for `answer_triage`, which it widens |

What Orbit keeps from every resident, and the class each would need: granting or widening rights is `grant`; secrets, sign-ins and host changes are `credentials`; releases, tags and publishing are `release`.

The classes are Formation's `CATALOG` (`crates/formation-core/src/app/grant/catalog.rs`), twelve in all, checked name by name: `repair`, `ship`, `land`, `staffing`, `design`, `breaking`, `direction`, `release`, `operator`, `override`, `credentials`, `grant`. The last two are marked not grantable there, which is Formation's half of the floor. Five have no Orbit right: `staffing`, `design`, `breaking`, `release` and `override`. `design` and `breaking` appear in Orbit as task tags that keep a task from a resident. `override` names Orbit's operator override, which a bound seat does not need.

**Why `jobs` is `operator`.** An earlier draft of this design left `jobs` without a class and proposed widening `repair` to take it. `operator` is the better home, for three reasons.

- **A catalog job can be any job.** The right reaches every directly runnable job in the catalogue, not only cleanup. `repair` covers retrying and repairing a delivery, and most jobs are not that.
- **It fails closed.** Nobody below the admiral holds `operator` by default, so a resident runs jobs only where the operator granted the class, as the right must be granted today. Under `repair` every sergeant, and every captain without one, would hold it by default.
- **It changes no catalog.** Widening `repair` would change what a built-in class covers in every installation, for one tracker's right.

The cost: `operator` also covers a scheduled-task change, a plugin install and starting a drain, so one grant gives all four. The routes Orbit ships keep a drain start with the admiral and put a scheduled-task change behind a reader, and a route on one operation narrows the rest ([§4](#4-the-route)).

**Orbit's decision kinds split in two.** Orbit labels each answer with a kind. Its approved routing design observes that the label mixed two questions: how hard the answer is to undo, and whose answer it is. The protocol keeps them apart.

| Orbit kind | Becomes |
| --- | --- |
| `routine`, `reversible`, `irreversible` | The **undo cost**, under the same three words. The tracker reads it from the option's action |
| `spend` | Class `direction`, which covers material cost |
| `authority` | Class `grant` on the gates Orbit keeps on its floor; `operator` elsewhere |
| `direction` | Class `design`, `breaking` or `direction` |
| `exception` | Class `exception`, new: waive an acceptance criterion, or deviate from a standard or a rule the admiral set |
| `taste` | Class `taste`, new: a preference of look, wording or naming only the admiral can state |
| `unknown` | No class. It is the admiral's, as is any class nobody else holds |

The task tags Orbit reads map the same way: `design` to `design`, `breaking-change` to `breaking`, `security` to `direction`.

- **Nothing stored changes.** Orbit's field keeps its name and its values. An option still carries one label. The protocol reads three of the values as an undo cost and the rest as the name of a class. An asker labels no more than it does now.
- **Two classes are added to the catalog:** `exception` and `taste`, held by the admiral by default.

**Why kinds do not stay a second list.** Keeping Orbit's kinds as they are, with their own table of four lists beside the classes, is the smaller change, and a second draft of this design chose it. This design does not, for one reason: **a list that lets a reader settle a kind of decision is authority.** Orbit's configuration can place `breaking` or `spend` on the quorum list, and a panel may then settle such a decision with no grant behind it. Authority would have two homes, the grants and the kind table, and two acts for one intent: moving a kind to a weaker list, or granting a class.

The two also name the same things. Kind `direction` is the classes `design`, `breaking` and `direction`; kind `authority` is `grant` and `credentials`. Where a chief holds `direction` under a limit, the kind table would send a `direction` decision to the admiral and the grant would send it to the chief, and something would have to rank them. With kinds as classes there is nothing to rank: the holder is whoever holds the class, and a route only adds a wait. Letting a panel settle `breaking` then takes a grant and a route, and both are visible.

The cost: this changes a line of Orbit's routing design the operator approved the day before. That design's kinds and readers are not built, so the change is to its text. It is open point 2 in the [overview](1_overview.md#4-open-points-for-the-operator).

**What collapsing costs.** Three rights fall under `ship`. A resident that held `dispatch` without `promote` could run approved work and approve none. Under classes that narrowing is a route on the approving operation, not a missing right. The gain is one list a person can read for every captain. The owner host's default rights were empty when Orbit's routing design was written, so no live record depends on the finer split.

**Passed over.**

| Alternative | Why not |
| --- | --- |
| Keep rights, and publish a table from class to rights | Two vocabularies remain, and every reader translates |
| A class for each right | The catalog triples for a split no live record uses. Delegated authority chose coarse classes for the same reason |
| Map ranks onto the tracker's roles | Passed over in delegated authority, and still wrong: a rank is not a capability. Here the tracker's rights take Formation's names, not the reverse |

## 3. Which seat answers

Every option of a decision has a **class** and an **undo cost**. The tracker sets both wherever a machine can see them: the option's action, the gate the request was raised on, the task's tags. The asker states them only where nothing else can, and a reader may raise them.

1. **The holder** is the nearest seat, from the asker upward, that holds the option's class in that workspace. The asker counts. With no such seat it is the admiral.
2. **The route** says what the holder needs before its answer stands ([§4](#4-the-route)).
3. **A decision opens at its recommended option.** An answer whose route is stricter is refused, and the seat passes the decision up with the class it sees.
4. **A wait is not a decision.** A task that only waits for a condition raises nothing and returns when the condition holds. That is the tracker's mechanism.

| Route | Before the answer stands |
| --- | --- |
| `alone` | Nothing. The holder answers, and the answer is listed for the layer above |
| `reader` | One other seat has read it. When the holder sits above the asker, the escalation is that read. When the holder is the asker, a peer reads |
| `quorum` | A panel of peers agrees |
| `admiral` | The admiral answers, whoever holds the class |

**The shipped routes are three lines,** and they reproduce the defaults Orbit ships and the defaults its routing design approved:

| Undo cost | Route |
| --- | --- |
| `routine` | `alone` |
| `reversible` | `reader` |
| `irreversible` | `admiral` |

Everything else follows from who holds the class. A class held by nobody below him is the admiral's. A floor class is always his. A run holds no class, so a run's question always meets one reader, its captain.

**Orbit's gates under this table.** Each row gives the outcome Orbit has or has approved, which the move leaves unchanged.

| Orbit gate | Asked by | Class and undo cost from | Answered by |
| --- | --- | --- | --- |
| `block_triage`, `agent_request` | A run | The option's action, the task's tags, the asker | The workspace's captain where it holds the class and the route is `alone` or `reader`; otherwise the admiral |
| `consensus_call` | A captain | The operation's class, and its route | The reader, the panel or the admiral |
| `consensus_decision` | A captain | The classes it is tagged with; the strictest route applies | The same |
| `pilot_admission`, `proposed_approval`, `review_approval`, `script_grant`, `plugin_request` | The tracker | `operator` | The admiral. The act itself, an approval or a landing, is a call under `ship` or `land` |
| `resident_authority` | Any seat, by relay | `grant` | The admiral. On the floor |

**What this table does not yet do.** In Orbit a decision that no captain may settle goes to the operator's queue. It does not pass the chief, because Orbit cannot bind a session to a seat. Putting the chief on that path is a later stage ([§10](#10-build)).

## 4. The route

**Recommendation: a fourth record in the house catalog.** A grant says who may decide. A rule says how a seat acts. A permit says what the host runs without asking. A **route** says what must happen before an answer stands.

| Field | Meaning | Why it is there |
| --- | --- | --- |
| `id` | A short slug, unique in the catalog | `protocol explain` and the tracker's log cite it |
| `class` | Optional: one class | Routes a kind of decision |
| `undo` | Optional: `routine`, `reversible` or `irreversible` | Routes by what the answer costs to take back |
| `operation` | Optional: one tracker operation, in the tracker's own selector form. Not with `class` or `undo` | Routes one act, such as a single maintenance job |
| `workspace` | One to 32 workspaces, or `all` (the default) | As for a rule |
| `consult` | `alone`, `reader`, `quorum` or `admiral` | The four lists Orbit has, under the protocol's words |
| `source` | Where and when the operator gave it | The same field every catalog record has |

```json
{
  "routes": [
    {"id": "undo-free", "undo": "routine", "consult": "alone", "source": "<…>"},
    {"id": "undo-rework", "undo": "reversible", "consult": "reader", "source": "<…>"},
    {"id": "undo-never", "undo": "irreversible", "consult": "admiral", "source": "<…>"},
    {"id": "breaking-panel", "class": "breaking", "workspace": ["site"], "consult": "quorum", "source": "<…>"},
    {"id": "store-cleanup", "operation": "tracker.job.run name=store-cleanup", "consult": "reader", "source": "<…>"}
  ],
  "consult": {"quorum": "majority", "leaders": ["site-0-capt"]}
}
```

- **The most specific route applies.** An `operation` route before a class route, a route naming both `class` and `undo` before one naming either, a workspace before `all`. A tie takes the stricter route. This is the rule Orbit's classifier has.
- **A route never grants.** It adds a wait. A seat that does not hold the class is not helped by a route of `alone`. A mistake in the routes makes seats ask too often and cannot make one act too far.
- **The floor cannot be routed.** `house check` refuses a route on `grant` or `credentials` (`route_on_floor`). A tracker refuses the same for its own floor, whatever document it is given.
- **Standing only.** There is no `route add`. A route decides what happens without the admiral, so it changes by a catalog diff he approves, as a permit does ([seat home](../seat-home/2_design.md#2-standing-only)).
- **Refused whole:** a duplicate id, an unknown class, an `operation` together with `class` or `undo`, a route with none of the three, an unknown `consult` value, and a route on the floor.

```sh
formation protocol export --catalog <path> [--json]
formation protocol explain --seat <seat> (--class <class> [--undo <cost>] | --operation <selector>) [--workspace <ws>]
```

`protocol export` reads the catalog file alone and prints the protocol document ([§5](#5-the-protocol-document)). It writes nothing. `protocol explain` prints who holds a class for a seat, the route that applies and the record that decided it, so a route can be checked before a seat meets it.

**Passed over.**

| Alternative | Why not |
| --- | --- |
| A `consult` field on the class | Orbit routes single operations and whole undo costs. A field on the class reaches neither |
| Routes as rules with `enforced_by` | A rule is a sentence a seat reads. A route is read by a machine and needs typed fields |
| Keep Orbit's list names (`no_approval`, `leader_approval`, `quorum_approval`, `operator_only`) | They name the approver from inside one tracker. `leader` is one way a reader is chosen, and `operator` is the admiral |

## 5. The protocol document

The document is what a tracker loads. It is everything the protocol says that a machine can check.

| Part | Content | From |
| --- | --- | --- |
| Classes | Each class, whether it is on the floor, its default holder | The built-in catalog and the house classes |
| Holders | Each standing grant and withhold: rank or seat, class, workspace | The house catalog |
| Routes | §4's records and the consult settings | The house catalog |
| Identity | A format version, the catalog's revision, a digest of the document | Computed |

- **Standing entries only.** The export reads the catalog file and nothing from a room. A day grant never reaches a tracker ([§7](#7-a-session-or-a-resident-alike)).
- **A default that depends on the lineup counts for nothing.** The captain's `repair`, held only where there is no sergeant, is not exported. A resident captain that should repair needs a house grant. This is the rule a permit follows, for the same reason: the file is evaluated with no room.
- **A limit in words is exported and fails closed.** A tracker cannot read "a setting a later change can undo". It treats a limited grant as not held. To give a seat a narrow reach in a tracker, the operator writes a route on the operation.
- **A tracker's seat is a rank in a workspace.** Orbit's seat for a workspace is the captain's seat of that workspace. A resident there holds what the document gives the rank `captain`, or that seat by name, in that workspace.

**What the tracker does with it.**

| Step | Rule |
| --- | --- |
| Load | The operator's own act, through a command of the tracker's that is on its floor. A seat cannot load a document |
| Store | The tracker keeps the document and its digest in its own store. Every later check reads that copy |
| One source | With a document loaded, the tracker refuses its own lists and default rights as a second source |
| No document | A tracker with none loaded works from its own lists, as it does today. A load that fails changes nothing and is reported; the tracker never falls back to a weaker table |
| Classify | The tracker's catalogue says which class and undo cost each of its operations has. That is a fact about the tracker and stays there |
| Report | The tracker prints the loaded digest. Formation's start procedure compares it with the export and reports a difference once. It repairs nothing |

**Passed over.**

| Alternative | Why not |
| --- | --- |
| The tracker asks Formation on each call | A resident's every write would depend on a second process and a second store. Orbit's consensus design rejected this form for that reason, and it is still right |
| The tracker reads Formation's room store | Day state a seat can enter would decide what a resident may do |
| Formation writes the tracker's configuration file | Formation would carry one tracker's file format, and the tracker would still define the lists |
| Each side keeps its own table and a check compares them | It is the present state with a report added |

## 6. What moves and what stays

**Moves to Formation.** Each line is a rule about who answers. Its text leaves Orbit's design and is cited from here once the stage that moves it lands.

| Concept | Orbit document it comes from |
| --- | --- |
| The four lists as a concept, and which operation or decision sits in which | `docs/design/resident-consensus/2_design.md` §1, §2 |
| The operator's decision tags and their lists | the same, §2, §7 |
| `quorum` and the preferred `leader` seats | the same, §2 |
| The reader: never the asker, who reads when the asker leads, the required `checked` | the same, §5 |
| The panel: its members, the minimum of three, sealed ballots, no casting vote | the same, §6 |
| The strictest tag applies; a reader adds a tag and never removes one; a decision with no reader is listed for veto | the same, §7 |
| An appeal goes up and never sideways; a peer's answer is never the human's | the same, §4 |
| The leader holds no other authority and rotates; a dispute moves a settlement up one list; who may call an election and how it is won | the same, §8, §9 |
| A seat is known by its seat name only | the same, §10 |
| Which classes of act are only the operator's | the same, §11 |
| The names of the rights | `docs/design/resident-orchestrator/specs/mandate-and-authority.md`; `resident-consensus/2_design.md` §12 |
| Only the human widens; narrowing is free | `mandate-and-authority.md`, Widening and Narrowing |
| The chief relays and does not answer for the human | `docs/design/resident-orchestrator/` (the manager channel); `resident-consensus/2_design.md` §13 |
| Default rights of a seat | `docs/design/standing-residents/2_design.md` §4 |
| The rule of three lacks: a condition, a second reader, the operator | `docs/design/human-decision-channel/specs/decision-routing.md` §1 |
| The list of kinds only the operator holds | the same, §1 |
| Which task tag means which kind | the same, §2 |
| The route rules: opens at the recommended answer, the asker never settles, a run's request meets one reader | the same, §3.1 |
| Who reads a run's request | the same, §3.2 |
| What a reader may do: answer at or below its list, pass up | the same, §3.3 |
| The `answer` right | the same, §3.4. It becomes the reader's position |
| The default holder of each gate | the same, §5 |
| That a seat is held by a resident's tour or by an attending session, one at a time | the same, §6.1, §6.2 |

**Orbit keeps.** Each line is how a rule is recorded, enforced or made fast.

| Concept | Orbit document |
| --- | --- |
| The decision request: gates, states, the stale guard, expiry, reuse of an open request | `docs/design/human-decision-channel/2_design.md` |
| The hold: refusing the call, binding the approval to the exact call, running it once, lapse and `in_doubt` | `resident-consensus/2_design.md` §4 |
| Matching a call to a route: selectors, most specific wins, `explain` | the same, §3 |
| The lease row, its term and renewal; installing an election's winner | the same, §8, §9 |
| Ballot storage and sealing | the same, §6 |
| Wakes addressed to a seat, and every timer | the same, §5; `standing-residents/2_design.md` §6 |
| Hiding crew, model and provider by caller; the check on written text | `resident-consensus/2_design.md` §10 |
| The floor in code | the same, §11 |
| Shadow mode and the agreement figures | the same, §11 |
| The operator's digest, reversal of a settlement, the override mark | the same, §11; `decision-routing.md` §7 |
| Which of its operations a class reaches, and the guard's refusals | `mandate-and-authority.md`, Rights → tools |
| The authority record on the mandate and its revisions | the same, Authority record |
| How it knows a caller: the run's broker, a session id | `decision-routing.md` §6 |
| The class and undo cost of each of its own operations and option actions | the same, §2 |
| Waits: a requeue under a condition, and its bounds | the same, §4 |
| The keeper, tours, cadence and checkpoints | `standing-residents/2_design.md` |
| Delivering a question to the person | `human-decision-channel/2_design.md` |

**In what order.** Nothing moves at stage 0. The right names move at stage 1, shown beside the old ones. The lists, the tags, the consult settings and the default rights move together at stage 3, when the tracker loads the document, because a tracker with half a table has two sources. The rules of reader, panel, dispute and election move as text at stage 3 and change no code: Orbit's mechanism already follows them. [§10](#10-build) has the stages.

## 7. A session or a resident alike

The protocol addresses a seat. Today the two ways of filling one are treated differently in eight places.

| Subject | A session in the seat | A resident in the seat | Under the protocol |
| --- | --- | --- | --- |
| Words for authority | Classes | Rights | Classes (stage 1) |
| Where standing authority comes from | The catalog, the house catalog | A configuration key and a request on the floor | The house catalog, through the document (stage 3) |
| A grant given mid-shift | A day grant, effective at once | Nothing reaches a resident without the admiral's own answer | Unchanged, and now stated: day grants bind Formation's records only |
| Its own question | Settles alone under any class it holds | Alone only when free to undo; otherwise a reader | One rule, §1. For sessions, a later stage |
| A peer check | None | Reader and quorum | The same groups and rules. For sessions, a later stage |
| What it cannot settle | Goes to the chief, then the admiral | Goes to the operator's queue | Through the chief. A later stage |
| A run's question | Nothing routes it. The run blocks and the operator answers | Its workspace's seat reads it (approved, not built) | Escalate one layer |
| Enforcement | None. A record and an audit trail | The tracker's guard | One protocol at two strengths, until a session can be bound |

- **A seat has one holder at a time:** a resident's tour, or a session attending it. Orbit's routing design describes attending; Formation's unit rules already keep a lineup and a standing seat from both owning a workspace's attention.
- **Only standing entries reach a tracker.** A day grant is entered by a seat, often the seat that gains from it. Formation marks it and the admiral reads it later, which suits a record with no enforcement behind it. A tracker enforces, so what it enforces comes only from the file the admiral approved as a diff and loaded himself. A relayed widening for a resident stays the tracker's floor request.
- **The role files keep their present line.** A session captain does not answer a request on an Orbit consensus gate. That holds until a session can attend a seat and be bound like a tour.

## 8. Recorded decisions this changes

| Record | Today | After |
| --- | --- | --- |
| [Delegated authority, overview](../../delegated-authority/1_overview.md) | A resident's authority is Orbit's, not Formation's | The vocabulary, the standing holders and the routes are Formation's. Enforcement is Orbit's |
| [Delegated authority, goal](../../delegated-authority/1_overview.md#goal) | Formation reads nothing from a tracker and changes nothing a tracker permits | Formation still reads nothing from a tracker. A tracker now loads Formation's standing record |
| Orbit, `resident-consensus` decision 1 and §14 | The gate, the lists and the ballots live in Orbit; an outside tool that decides was rejected | The guard, the store, the wake, the queue and the log stay. The lists become a loaded document. No outside tool is asked at run time, which is what was rejected |
| Orbit, `decision-routing.md` §9 and §10 | Orbit reads only its own authority records, never a coordination layer's files | Orbit loads the document by its own operator-only command and reads its own copy. It still reads none of Formation's files at run time. This reverses a line approved the day before, and needs the operator's word |
| Orbit, `decision-routing.md` §1 | Three kinds are added to the answer's risk field | The kinds are classes, and the field keeps only the undo cost. Its stages that add kinds and readers build on classes |
| Orbit, `mandate-and-authority.md` | The authority record lists rights | It lists classes. A tour lasts a day, so no record is migrated |
| Unchanged | The floor in code; a plugin's requests are the human's only; narrowing is free; a route or a list only ever adds a wait; no session writes a permission file ([seat home](../seat-home/4_decisions.md)) | |

## 9. The renames

The glossary adopted four renames. Sizes are counts of matching lines from one survey of both repositories and are approximate.

| Rename | Size | Names another program or a stored record reads | Plan |
| --- | --- | --- | --- |
| Formation: a seat's handoff → **relief note** | About 125 lines in 40 files, prose only | None | One pull request. The text says a relief note is stored as a notes-store `handoff` entry, which keeps its name. The seat card's `handoff:` line is that entry and stays. Vendored standards are not touched |
| Orbit: manager → **chief** | About 160 lines of prose and skill text, 40 comments | One: the MCP role value `manager`, used as a command flag value, a configuration value, in goldens, and in a file Formation ships | Prose and skill files first. Then `chief` becomes the role's name and `manager` stays accepted as an alias, with Formation's file changed in the same release |
| Orbit: a resident's shift → **tour** | About 120 lines of prose, 115 of private code, 40 of tests | A configuration key (`resident.shift_start`), a seat state (`between_shifts`), a skip reason, two digest keys, three event names, one stored actor string | New names are written; old names are still read. Formation's text that mirrors the seat state changes in the same release. Done before stage 3, so the document's commands never ship the old word |
| Orbit: handoff → **submission** | About 8,800 lines in 1,000 files | Many: store row kinds, a frozen migration, tool and command names, refusal codes, event names, stored run checkpoints | **Prose and the glossary only.** See below |

**Why `submission` should stop at prose.** In Orbit's code the handoff record is the delivery record. It serves a follower handing its evidence to the owner, and also the owner's own runs and deliveries with no diff. Its name is in frozen migrations and in stored checkpoints that old runs still read. A rename there buys no behaviour and risks every stored record. The recommended form: Orbit's documents and skill text say *submission* for the act of handing evidence to the owner, the glossary notes that Orbit's identifiers keep `handoff` for the record, and commands change only if the two words are seen to confuse someone.

**Two collisions to settle with the renames.**

- **A tour's handoff.** Orbit has a "shift handoff": what one tour leaves the next in the same seat. It is the relief note, and takes that name with the tour rename. The stored keys follow the same alias rule.
- **A resident's `handoff` outcome and `handed_off` state.** A resident ends by handing its assignment to review. This is a third sense the glossary does not name. It is left as it is here and listed in [§12](#12-glossary-edits-proposed).

Each rename is its own pull request and carries no change of behaviour.

## 10. Build

One stage at a time. Each shows something before the next starts.

| # | Stage | Changes | Shows |
| --- | --- | --- | --- |
| 0 | **The vocabulary on paper.** No code | This design, accepted. A page in Orbit's documents listing each governed operation with its class and undo cost, written by reading its catalogue. The 200 decision requests already sampled, and one day of Formation requests, labelled by hand with a class and an undo cost | Whether every operation and every sampled decision has a class. The count with none decides whether §2's list is enough before any format is fixed |
| 1 | **Classes in the tracker, shown and not enforced** | Orbit: a class and an undo cost on each governed operation; its views print the class beside the right. Formation: `exception` and `taste` in the catalog | §2's table is held by a test, not by prose. No operation is without a class |
| 2 | **Routes and the document** | Formation: the route record, its checks, `protocol export`, `protocol explain`. No change to a tracker | The operator's present lists and default rights written as one catalog diff. For a week of Orbit's logged classifications, `protocol explain` names the list Orbit logged |
| 3 | **The tracker loads the document** | Orbit: the load command, the stored copy, the digest; the authority record holds classes; its own lists and default rights are refused while a document is loaded. Formation: the start step that compares digests | A replay of the same week gives the same list for every call. Shadow figures are unchanged |

Stage 0 and stage 1 of Orbit's routing design, turning on what is built and making a wait raise no request, are mechanism only. They need nothing from here and go first.

**After stage 3,** each of these closes one difference of §7. Each is its own design step and its own approval, and none is designed here.

| Step | Closes |
| --- | --- |
| Orbit's routing stages that add kinds, routes and readers, built on classes | A run's question meets its captain |
| A session attends a seat, bound as a tour is | Enforcement is the same for both fills; the role files' line about consensus gates is lifted for a bound session |
| The chief on the path of a tracker's decisions | A resident's question goes through the chief, and the chief stops using the operator override to answer |
| Reader and quorum for seats filled by sessions, and for the layers above a workspace | Peer checks above the workspace layer |
| One record for a decision: a request about a tracker's record is raised as the tracker's decision | Two records for one question |

## 11. Verification

| Result | Check |
| --- | --- |
| Every right has a class or is named as having none | A golden test in Orbit prints each governed operation with its right and class; §2's table is checked against it |
| A route lands where intended | `protocol explain --seat site-0-capt --class ship --undo reversible` names `reader` and the route `undo-rework` |
| A route never grants | For a seat that does not hold the class, `protocol explain` reports no holder whatever the route |
| The floor holds | `house check` refuses a route on `grant`; a tracker given a hand-edited document that routes a floor act keeps it with the admiral |
| Day state reaches no tracker | After a day grant of `land` to the captain rank, `protocol export` prints the same digest |
| A limit fails closed | A grant with a limit is exported with it, and the tracker's view shows the class as not held |
| The move changes nothing | Stage 3's replay: every logged call of one week gets the list it got |
| One source | With a document loaded, a tracker configuration that still sets its own lists is refused at load |
| A stale document is seen | After a catalog change and no load, the start step reports the two digests once |

## 12. Glossary edits proposed

The design changes no adopted term. It adds two and asks for two clarifications.

| Term | Proposed line |
| --- | --- |
| **Route** (new) | What must happen before an answer stands: `alone`, `reader`, `quorum` or `admiral`. Orbit's four consensus lists are routes |
| **Undo cost** (new) | What it takes to take an answer back: `routine`, `reversible` or `irreversible`. With the class, it decides the route. Orbit's `kind` is retired as a word: its other values are classes |
| **Relief note** (clarify) | Also what one tour leaves the next in the same seat, which Orbit calls a shift handoff |
| **Submission** (clarify) | The act of handing delivery evidence to the owner. Orbit's identifiers and stored names keep `handoff` for the record |

Not named by the glossary, and left alone here: a resident's `handoff` outcome and its `handed_off` state.

## 13. Concerns & Honest Limitations

- **The document can be stale.** A catalog change does nothing in a tracker until the operator loads it. The digests show it; nothing repairs it.
- **Collapsing rights widens what one grant gives.** `ship` gives a resident approval as well as dispatch. A route narrows it, and a route is a wait, not a refusal: a resident that tries is held and its request reaches the admiral.
- **Two strengths.** A resident is refused by a guard. A session is bound by its instructions and an audit trail. Until a session can attend a seat, "alike" is true of the rules and not of their enforcement.
- **A limit in words has no machine form.** Failing closed is safe and blunt: the chief's limited `direction` gives a resident nothing.
- **A consult group is one host's seats.** Seats on several hosts checking each other needs a leader and a ballot that no single store holds. That is the network the glossary names and is not designed here.
- **Who reads the chief's settlements** is open. The chief has no peer at its layer. Today the admiral reads its log.
- **Labelling rests on the asker** wherever a machine cannot see the class. A reader may raise it. Shadow measures both, as Orbit's routing design already says.
- **The mapping has three judgement calls:** `config` to `direction`, and `auto_task` and `jobs` to `operator`. Stage 0 is where the operator checks them.
- **One grant of `operator` is wide.** It gives jobs, scheduled-task changes, plugin installs and drain starts together. Routes narrow it; a route is a wait and not a refusal.

**Not checked.**

- Two code lists were read: Orbit's `ResidentRight::ALL` and Formation's class `CATALOG`. No other code was read. Orbit's guard, its operation catalogue and its floor are described from its design documents.
- Which operations each right reaches is from Orbit's mandate spec, not from its guard.
- Which list Orbit ships for each operation, and so whether the three shipped routes reproduce all of them. Stage 2's comparison is the check.
- Orbit's resident-orchestrator design and decisions beyond the mandate spec, its manager-channel spec, its distributed-drain design, and the body of its decision-channel design.
- The rename sizes are one survey's line counts, not a list of edits.
- Whether a tracker other than Orbit could load the document. None exists to try.
- Only the documentation gates were run (`make ci-fast`). No test and no command of either tool.

## Task References

No public issue or pull request is cited.
