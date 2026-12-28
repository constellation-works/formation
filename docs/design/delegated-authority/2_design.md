---
title: Formation — Delegated authority design
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-28
status: Accepted
feature: delegated-authority
doc_role: design
summary: Authority classes, grants, request routing, settlement and the roster rules that support them.
---

# Formation — Delegated authority design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

## Contents

- [Shape](#shape)
- [Decided](#decided)
- [Proposed: one keeper for the authority record, and bound targets](#proposed-one-keeper-for-the-authority-record-and-bound-targets)
- [Build](#build)
- [Verification](#verification)
- [Concerns & Honest Limitations](#concerns--honest-limitations)
- [Task References](#task-references)

## Shape

Three records, kept together because each needs the other two: a request has a class, the class and the grants say who settles it, and the settlement names the grant.

| Record | Holds | Lives in |
| --- | --- | --- |
| Class | A named kind of decision and who settles it by default | A catalog file in the skill; a house file may add classes |
| Grant | A rank or seat, a class, a workspace, a limit, a lifetime | The group for a day grant. House files can only withhold. |
| Request | One ask: its class, options, recommendation, who holds it now, and how it was settled | The group |

### Classes

The catalog names the rows of today's authority table so that a grant can point at one. The default holders are today's.

| Class | Covers | Default holder |
| --- | --- | --- |
| `repair` | Retry a check, repair a session-owned pull request or, in repair mode, a red or conflicting one, clear an unambiguous pilot finding, file a fix or a friction | Sergeant; the lieutenant where there is none |
| `ship` | Approve and ship a fix, an approved design, a non-breaking refactor, an improvement or a small scoped feature | Lieutenant |
| `land` | Land a reviewed pull request | Lieutenant |
| `staffing` | One reinforcement squad for a repository | Colonel |
| `design` | Approve a design or a major feature | General |
| `breaking` | A breaking change | General |
| `direction` | Product scope, architecture, security, material cost, an irreversible action | General |
| `release` | A release, a tag, publishing | General |
| `operator` | A decision that needs the operator's identity, a routine change, a plugin install, starting a drain | General |
| `override` | Put a tracker's operator override in front of one refused command, for an act in the seat's own rows | Nobody |
| `credentials` | Credentials and sign-ins | General; never granted |
| `grant` | Giving or taking back authority | General; never granted |

- **Two classes cannot be granted.** Either would let a seat widen its own reach. `formation grant add` refuses them, and a house file cannot change that.
- **A house file may add a class** for a decision this catalog does not name, such as a wording fix to documents several repositories share. It may not remove one.
- **A class is coarse on purpose.** A grant narrows it with a limit in words (below), so the catalog does not grow a sub-class for every case.

### Grants

A joined session needs no `--group`.

```sh
formation grant add --to colonel --class direction --workspace all \
    --limit "a setting inside one workspace that a later change can undo" \
    --for day --source "<chat and time the general said it>"
formation grant withhold --to lieutenant --class land --workspace site --for day --source "<…>"
formation grant revoke <grant>
formation grant list --history [--json]
formation grant list [--seat <seat>] [--by <axis>] [--class <class>] [--workspace <workspace>] [--rank <rank>] [--origin <origin>] [--json]
formation grant check --seat <seat> --class <class> [--workspace <workspace>]
```

| Field | Meaning |
| --- | --- |
| `--to` | A rank or one seat. Any rank can hold a grant, the major included |
| `--class`, `--workspace` | What it covers. `all` (exact case) means every workspace in the group; any other name must be a workspace some seat is assigned through `workspace` or `workspaces` |
| `--limit` | A condition in words. The holder judges whether a request meets it, and the settlement shows the limit beside the choice |
| `--for` | `day` ends with the group. Once `formation group close` has closed it, the grant authorizes nothing: `grant check` answers `not_authorized`, and every grant and request write is refused with `group_state`. Suspending a group does not end its grants. Persistent delegation is unavailable. |
| `--source` | Where the general said it. The words themselves stay in the private store or the house file, never in this skill |

- **`withhold` narrows a default.** It is how a direction that takes a default away is recorded, such as one that leaves landing in a workspace to the general for a day: the same record as a grant, with the opposite effect.
- **Who enters a grant.** The general from a terminal, or the seat in whose chat he said it. A grant entered by the seat that gains from it is marked `self-entered` in every list.
- **Who revokes a grant or loads the house file.** The general from a terminal, or the opening colonel. Any other seat is refused with `opening_colonel_required` and nothing changes.
- **A change is mailed.** `add`, `withhold` and `revoke` send one envelope to each joined seat whose reach changed, so no seat learns of it from a relay.
- **Grant writes need a known workspace.** `grant add` and `grant withhold` spell-check the workspace as `invalid_workspace`, then require `all` (exact case, the default when omitted) or a workspace some seat in the applied roster is assigned. Anything else is refused with `unknown_workspace`, the same rule and code as `request open`, and stores and mails nothing: a typo or an `ALL` case slip cannot look like a successful delegation. The `grant list` view filter below stays spelling-only and still accepts an unstaffed workspace.
- **House files can restrict authority.** Load a version 1, 2 or 3 catalog with `formation house load`. No catalog can extend authority. A group grant ends with that group, and a closed group accepts no grant or request write: its pending requests stay open in its record and `request carry` moves them to the next group.

A version 1 catalog can still declare classes and withholds.

```json
{
  "version": 1,
  "classes": [
    {"name": "wording", "covers": "A wording fix to shared documents", "holder": "nobody"}
  ],
  "grants": [
    {"effect": "withhold", "to": "lieutenant", "class": "land", "workspace": "site",
     "source": "<…>"}
  ]
}
```

- **A class** has a `name`, `covers`, an optional `holder` (`general` by default, or `nobody`) and an optional `note`. It is granted, checked, listed and requested like a catalog class in that group, and it can never take the name of a catalog class.
- **An entry** has the grant's own fields: `effect`, `to`, `class`, `workspace` (default `all`), `limit` and a required `source`. Only `withhold` is accepted. Its lifetime is `standing`.
- **Refused whole, changing nothing:** a grant or withhold naming `grant` or `credentials` (`class_not_grantable`), a class that removes (`class_not_removable`) or reuses a catalog name (`class_exists`), an unknown class or holder, a version outside 1 through 3 (`unknown_grants_version`) and a malformed document (`invalid_grants_file`).
- **A load replaces.** It matches each stored house entry once by effect, target kind, target, class, workspace, limit and source. Matched rows keep their ID, writer and timestamp. The same transaction revokes unmatched rows, inserts new rows in file order and mails each joined seat whose reach changed. The same file again changes nothing. Day grants are untouched, and `grant revoke` refuses a house entry (`grant_standing`).
- **Listing.** A house entry shows `standing` and the house file as its origin. The seat list marks it `house withhold`.

### Grant history

`grant list --history` uses the same caller and group checks as the active list. Its separate read includes revoked and replaced rows in ID order. It exposes the stored writer and remover separately, distinguishing a terminal, a relay, an unknown older actor and the migration that retired standing grants. The history view never feeds the effective authority calculation. Empty history prints a diagnostic on stderr and an empty `grants` array in JSON mode.

### Effective authority

`formation grant list --seat <seat>` prints what that seat settles now and where each line came from.

| When two entries disagree | The one that applies |
| --- | --- |
| One names the seat, one its rank | The seat |
| One names the workspace, one says `all` | The workspace |
| Group, house file, catalog | The group, then the house file, then the catalog |
| Same on all three | The later one; a `withhold` over a grant entered at the same time |

A rank grant reaches the repositories its holder is assigned (`workspace` plus any `workspaces`), so a lieutenant's `all` row covers each of that lieutenant's own workspaces. The colonel serves the whole group: its row for `all` covers every workspace, whatever its roster entry names, and `grant list --seat <colonel>` shows it as `all`. That row says what it may settle. The [routing](#request-routing-table) decides who holds a request.

A captain has no default. Under a grant it reaches only the repositories of platoons that report to it now, so moving a platoon away ends that reach at once.

### Who settles a class

`formation grant list --by <axis>`, or any of `--class`, `--workspace`, `--rank` and `--origin`, prints what each seat in the applied roster settles or has withheld, grouped by the axis: `class` (the default), `workspace`, `seat`, `rank` or `origin`. `--seat` narrows it to one seat. It is the effective list of every seat read once, so the precedence above decides each line.

- **Scope.** A line's `workspace` is the workspace its entry was entered for, so a grant for `all` reads `all` on every seat it reaches. `applies_in` is the workspace the seat settles it in, which for a lieutenant is its own. A catalog default has no entry and takes the workspace it applies in. `--workspace` keeps the lines whose `applies_in` is that workspace or `all`. A staffed seat's own rows are resolved in every workspace assigned through its `workspace` and `workspaces`, plus any other workspace named by a seat-targeted grant for that seat. For a workspace with no grant entered specifically for it, the view evaluates the seat there as `grant check` does: a seat-targeted grant for `all` appears with `workspace` `all` and `applies_in` set to the filtered workspace. An eligible rank grant for `all` can win in each assigned workspace and produce a row there, including a secondary assigned workspace that no grant names; that row has `workspace` `all` and `applies_in` set to the assigned workspace. The colonel has no staffed workspace to confine it, so its seat-targeted or rank grant for `all` is a group-wide row that the view retains with `applies_in` `all` under any filtered workspace, unless the colonel has an entry for that workspace. In that case the view evaluates the colonel in the workspace as `grant check` does and lists the winner of that evaluation: a row entered for the workspace if it wins, and otherwise the wildcard grant that still wins, with `workspace` `all` and `applies_in` the filtered workspace. A seat-targeted `all` grant therefore keeps `applies_in` `all` only while nothing is entered for the workspace; once a lower-precedence contender, such as a rank withhold for that workspace, exists, the same grant ID is listed with `applies_in` set to it. This holds for a well-formed workspace with no staffed seat as well. With `--workspace`, each seat shows one winner per class, the entry `grant check` selects under the precedence above. An entry for the workspace replaces the seat's `all` line only when it wins that precedence: a seat-targeted `all` grant still beats a rank withhold entered for the workspace, and keeps `workspace` `all`. The class and `--origin` filters apply to the resolved winners, so an overridden entry cannot appear as effective.
- **Groups.** By class, groups follow the catalog order, then house classes, then classes only a grant names; `default_holder` is the class's catalog or house default, or `null` when the class has no catalog or house definition or when grouping by another axis. A class nobody settles is an empty group, unless a seat, rank, workspace or origin filter narrows the view. By workspace the `all` group comes first.
- **JSON.** `{"by", "filters", "groups": [{"key", "default_holder", "entries": [{class, seat, rank, seat_workspace, workspace, applies_in, effect, from, origin, grant_id, limit, relayed_by, self_entered}]}]}`.
- **Table.** One row per entry, the grouping axis as the first column; `FLAGS`, then `ORIGIN`, then `RANK` are left out first on a narrow terminal, except the axis column. `RELAYED BY` always stays.
- **Output mode.** All forms of `grant list` resolve the mode once: `--json`, then `FORMATION_FORMAT`, then the terminal. `--json` or `FORMATION_FORMAT=json` selects JSON for success and writes application refusals after argument parsing as JSON to stderr. In automatic mode, a piped refusal is JSON on stderr too; a refusal on a terminal is plain text. `FORMATION_FORMAT=human` gives a plain refusal even through a pipe. A nonempty list prints a table in non-JSON mode, whether stdout is a terminal or a pipe. An empty non-JSON list succeeds with empty stdout and a diagnostic on stderr; JSON mode emits the empty result as JSON.
- **Refusals.** An unknown class, rank or seat is refused. A workspace is checked by its spelling alone: anything other than `all` or 1 to 96 ASCII letters, digits, hyphens or underscores is refused as `invalid_workspace`. A well-formed workspace that no roster seat is staffed in is accepted, not refused; the view keeps the lines whose `applies_in` is that workspace or `all`: a staffed seat's seat-targeted grant for `all` with `applies_in` set to that workspace, and the colonel's group-wide rows with `applies_in` `all`. `--seat` with no other option is still the seat list.

`formation roster show <seat>` prints the same list live on its `settles` line. No copy is stored.

### The roster in the group

A grant to a rank, and the path a request takes, need each seat's rank, workspace and parent. The roster holds them. Opening a group writes it from the plan, and `roster add` and `roster update` change it. A seat's identity is the session that joined it, at one occupant generation.

### Requests

Any seat may open a request. Where it goes depends on the seat's rank, as the [routing rules](#request-routing-table) say.

```sh
formation request open --class design --record <task or pull request> \
    --ask "<one sentence>" --option "a: …" --option "b: …" --recommend a \
    [--binds <workspace>]... [--blocking] [--after <request>]
formation request advise <request> --recommend b --note "<why>"
formation request settle <request> --option a [--note "<…>"]
formation request pass <request> [--recommend a --note "<…>"]
formation request settle <request> --option a --general --source "<chat and time>"
formation request reopen <request>
formation request list [--waiting <seat>|general] [--settled-by <seat>|--relayed] [--since <time>] [--json]
formation request show <request>
```

| Command | Effect | Refused when |
| --- | --- | --- |
| `open` | Stores the request (with every `--binds <workspace>`, defaulting to the target workspace) and mails its holder, as the [routing table](#request-routing-table) shows. `--settle <option>` opens and settles in one step, for a seat using a grant on its own question. `--after <request>` opens it as a follow-up to the ruling that stands on its record | No roster, unknown class, unknown workspace (`unknown_workspace`), a standing ruling on the record that `--after` does not name (`ruling_exists`), `--after` with no standing ruling (`invalid_after`), or a routing refusal (`colonel_required`, `colonel_ambiguous`, `request_parent_not_colonel`, `request_parent_required`) |
| `advise` | Appends the recommendation to the record. While the request is open with a non-general holder, Formation mails that holder; it leaves the request's state and holder unchanged. No holder notice is sent for a settled or general-held request | — |
| `settle` | Records the choice and the grant that covers it (with several bound workspaces, the winning entry for each, sorted by workspace, as `settlement.workspaces`; a null `grant_id` is a catalog default, and the settlement's own `grant_id` is the lowest of them), and mails each joined seat it [reaches](#who-hears-a-settlement) once, with the request id on the envelope | No entry covers this seat, class and every bound workspace. The refusal names who holds the class. A binding of `all` is refused as `room_wide_binding` |
| `pass` | Moves the request to its next holder, as the [routing table](#request-routing-table) shows | The caller does not hold it, or the table shows a refusal (request and mail unchanged) |
| `settle --general` | Records the general's answer with where he gave it, and mails the [same seats](#who-hears-a-settlement). Run by the seat he told: the record, the list and the mail say `general, relayed by <seat>`, the mail comes from that seat, and `self-entered` is added when that seat had asked. From a terminal he settles without the flag | — |
| `reopen` | Marks a settlement overturned and returns the request to the general. It always mails the general, and mails each joined seat among the asker and the seat that settled it or relayed the answer, once each. A reopen a seat records with `--general` reads `general, relayed by <seat>` (with `self-entered` when that seat asked) in `request show` and in the `SETTLED BY` cell of `request list`, where it follows the decision as `reopened by …`. Its `overturned` entry in `--json` gives the seat, not the phrase: `reopened_by` and `reopen_relayed_by` name the seat, `reopen_self_entered` is true when it asked, and `reopened_at` gives the time. A terminal reopen reads `general (from a terminal)`; its entry sets `reopened_terminal` and omits the three seat fields. A record from before reopen tracking omits every reopen field and shows no reopen line. | The caller is a seat acting without `--general` |

The `all` refusal also applies to defaulted and older stored bindings, including records without a binding list whose target is `all`. They remain readable and the general can settle them; alternatively open a new request with concrete bound workspaces. Existing settlements remain unchanged. This avoids treating a group-wide grant as proof that narrower workspace withholds or limits were checked.

#### Who hears a settlement

Each of these seats gets one mail, if it has joined:

- the asker;
- every lieutenant assigned to a bound workspace;
- every captain with a seat assigned to a bound workspace anywhere below it in the
  reporting tree now, whatever that seat's rank;
- the colonel.

A stored request bound to `all` reaches the asker, every lieutenant, every captain and
the colonel. The general's answer goes to the same seats. Hearing a settlement gives no
part in it: the holder is the seat the request was routed to, and only a grant or default
for the class allows a seat to decide.

`request open --settle` is the exception today: it mails only the asker. The
[proposal](#which-seats-hear-a-settlement) gives it the same list.

**Opening reads the rulings first.** In the same write transaction as the insert, `open` looks for requests on the same `--record` that are settled now. A settlement a `reopen` withdrew is not one, so that request does not block. The refusal comes before routing: it stores nothing, mails nobody and leaves the routing table unchanged. It prints the newest standing ruling, by settlement time, and `--after` must name that request; any other value is refused with `ruling_exists` again. With no standing ruling, `--after` has nothing to name and is refused as `invalid_after`. `--settle` does not skip the check. The stored request gains no field: the audit event of an open records the request `--after` named as a request id, set only once the check has matched it, and a refused open leaves the value redacted (STD-05 §R13). Audit rows from earlier builds read as before. The check matches the record text only, so a ruling filed under another record, or given in chat and not yet recorded, is not seen.

### Request routing table

The `request_routing_golden` test in `crates/formation/tests/request.rs` opens and passes a request as each seat through the built CLI and writes the result to `crates/formation/tests/goldens/output/request-routing.txt`. `scripts/check-request-routing-docs.py` runs in `make docs-check` and fails when the table below differs from that golden. After an intended routing change, run `make goldens UPDATE=1`, then `python3 scripts/check-request-routing-docs.py --write`. Other documents link here and do not restate it.

Each row is one seat. `reports_to` is that seat's parent in the applied roster: `none` for no parent. `request open` is the holder after the seat opens a request. `request pass` is the holder after the seat passes a request it holds. `refused <code>` leaves the request and mail unchanged.

<!-- request-routing:begin -->
| Seat | `reports_to` | `request open` holder | `request pass` holder |
| --- | --- | --- | --- |
| colonel | none | `general` | `general` |
| colonel | `general` | `general` | `general` |
| major | none | `colonel` | refused `request_parent_required` |
| major | `colonel` | `colonel` | `colonel` |
| captain | none | `colonel` | refused `request_parent_required` |
| captain | `colonel` | `colonel` | `colonel` |
| lieutenant | none | refused `request_parent_required` | refused `request_parent_required` |
| lieutenant | `captain` | `captain` | `captain` |
| lieutenant | `colonel` | `colonel` | `colonel` |
| sergeant | none | refused `request_parent_required` | refused `request_parent_required` |
| sergeant | `lieutenant` | `lieutenant` | `lieutenant` |
| sergeant | `colonel` | refused `request_parent_invalid` | refused `request_parent_invalid` |
| private | `sergeant` | refused `private_no_seat` | refused `private_no_seat` |
<!-- request-routing:end -->

#### Routing rules

- **Route.** `request_parent_required`: the seat has no `reports_to`. `colonel_required`, `colonel_ambiguous`, `request_parent_not_colonel`, `request_parent_invalid`, `private_no_seat` and `unauthorized_session` enforce the `sergeant → lieutenant → optional captain → colonel → general` and `major → colonel` routes, active generation-bound sessions, and former-parent refusal (`not_authorized`) when a platoon moves out of a company.
- **Holders.** The operator identity is `general`. Built-in defaults are `repair` for `sergeant` (or `lieutenant` where no sergeant is staffed), `ship` and `land` for `lieutenant`, and `staffing` for `colonel`; `captain` and `major` hold no catalog defaults and settle only under explicit grants rechecked against current reach, limits and withholds. A company `captain`'s reach is strictly the workspaces of platoons currently reporting to it, so moving a platoon immediately strips former-parent authority even for seat grants. `private` holds no seat, mailbox or grant (`private_no_seat`). Cross-group `request carry` requires explicit named source and destination endpoints (`carry_endpoints_required` / `invalid_transfer`), never carries grants, and reassigns former-parent holders to the destination colonel or `general`. Identical request, receipt, grant or rule IDs in different groups remain isolated per group.
- **Recovery.** Correct the reporting line with `formation roster update <seat> --reports-to <parent>` as the colonel or the general. Retry the refused command after that.
- **`--settle` is not routed.** An authorized `request open --settle <option>` settles the asker's own question under its effective authority and needs no parent.

- **The asker reads the state, not the mail.** A message from another session stays a request and never an approval. A request in state `settled` is the approval. It names a seat and a grant that `grant check` confirms, the general from a terminal, or the general's answer as a seat relayed it. **The limit:** a relayed answer is that seat's report of his words. Formation checks neither the words nor the source, so only a terminal settlement is his own act.
- **A grant permits and never obliges.** A holder that is unsure passes the request up with what it found.
- **`--blocking`** means the asker's work has stopped. Everything else waits for the next batch.
- **A request's id names its group,** so one still open at close keeps its id when `formation request carry --from <source> --group <destination>` copies it into the next group. Carry authority is judged in each group separately. The general passes both checks when he runs it from a terminal with no session and no `--as` seat. Otherwise the destination requires its opening colonel: a session bound to that group's active colonel seat there, or, with no session, `--as` naming that seat while it is active there. A closed versioned source requires its opening colonel's occupant at close: a session caller whose session is the `replaced_session_id` on that seat's final `GroupClose` history entry — the occupant bound to that seat at close and released then, whoever performed the close, the general included — or, with no session, `--as` naming that opening colonel seat while its seat record exists in the source. A general-held request stays with the general. A seat holder keeps the request when it is the new roster's colonel or an ancestor of the asker there. Otherwise it goes to the new roster's colonel, or to the general if the asker or that colonel is missing.

### Routing

| Seat | What it does with an ask |
| --- | --- |
| Lieutenant, major | Settles what its own entries cover. Opens a request for the rest and names the request in its turn end. It does not end a turn with a question for the general |
| Colonel | Holds the requests the routing table sends it. Settles those its entries cover, citing the grant. For a design, an architecture question or a conflict between units, asks the major to `advise` when one is staffed. Passes the rest up, as the [routing table](#request-routing-table) shows, with one recommendation |
| Major | Advises on a request it is asked about. Settles only under a grant of its own |
| General | Answers in any chat. The seat he tells records the answer on the request |

The general may still decide anything in any chat, at any time.

### What the general reads

- **One list.** `formation request list --waiting general` is everything that waits on him. The colonel presents it at each wake and at the end of any turn he is in, each item with its options and one recommendation. The hand-kept lines on the colonel's record go. Blocking requests come first.
- **One log.** The same turn lists what was settled under a grant since the last time: the request, the choice, the seat and the grant. It also lists what a seat recorded in his name: the answers, reopens and grants that `request list --relayed` and `grant list --relayed` give, the active rules that `rule list --relayed` gives, and the retired rules (including retirements a seat recorded) that `rule list --relayed --retired` gives. He overturns a decision with `reopen` and revokes a day grant with `grant revoke` (a house-file grant or rule changes by loading the corrected catalog with `house load`). Formation undoes nothing; what was already done is undone by a new order.
- **Notice.** A `--blocking` request that reaches the general is announced at once through the host's notification where the colonel's host has one. Everything else waits for the list.

A grant suits a class whose decisions a later change can reverse, because the log is read after the fact. `release` and the irreversible half of `direction` are poor candidates, and the catalog says so beside them.

### Formation authority and a tracker's roles

| | Formation authority | A tracker's role or capability |
| --- | --- | --- |
| Answers | Which seat may decide this kind of question | What a call may do to the tracker's records |
| Held by | A rank or a seat, per workspace, for a day | A session's connection and its configuration |
| Changed by | The general's grant, mid-shift | Configuration the operator edits |
| Enforced | By Formation on its own records; elsewhere by the seat keeping to its entries | By the tracker refusing the call |

- A call the tracker accepts is not thereby authorized, as today. A grant does not widen what the tracker accepts.
- A seat that settles a request and is then refused by the tracker reports the refusal. The `override` class is the only entry that speaks of a tracker privilege, and it is granted like any other.
- A tracker's own decision requests stay where they are. A Formation request about the same question points at it with `--record`, and the seat that settles one answers the other when its tracker capability allows.

### Compatibility

- A group with no applied roster refuses `grant` and `request` with `no_roster`. Mail, watches and hooks are unchanged.
- The new tables are added by append-only schema steps, and an older store upgrades in place.

### Passed over

| Alternative | Why not |
| --- | --- |
| Keep adding dated paragraphs to the skill | It is the present state: thirteen of them, readable only whole, absent from the public plugin |
| Map ranks onto a tracker's roles | A tracker's role says what a call may do in one workspace. It has no word for approving a design, a reinforcement or a shared document, and where every session holds the same capability it tells the ranks apart not at all |
| A liaison seat that carries asks to the admiral | It moves the queue to another chat and settles nothing |
| Give the chief the admiral's whole reach | Releases and irreversible choices would be settled before he reads the log |
| Keep asks as open items in a notes store | The store is optional, knows no class or grant, and cannot refuse a settlement nobody was granted |
| Requests from every rank | A sergeant's routine asks to its captain are frequent and never reach the admiral. The form would cost more than it returns there |

## Decided

The operator, 2026-11-27, in the advisor's chat, approved the scope as drafted. Four points were open questions in the draft and were approved with the recommendation:

1. **What the chief holds on the first day.** `staffing` as today, `direction` limited to a setting inside one workspace that a later change can undo, `operator` limited to answering a tracker decision whose recommended option can be undone, and one house class for wording fixes to shared documents that change no version. `design`, `breaking` and `release` stay with the admiral. The log then shows which approvals he gives unchanged, and those are the next grants.
2. **A day grant a seat records takes effect at once,** marked `self-entered` and shown in the next log.
3. **A captain does not put a question to the admiral in its own chat.** It opens a request and says so. He may answer there anyway, and the captain records it.
4. **A `--blocking` request is announced through the host's notification** where the chief's host has one. Nothing else is.

## Proposed: one keeper for the authority record, and bound targets

Proposed on 2026-12-27. Rule 3 is built in the grant history view and catalog reload. Rules 1 and 2 and bound targets remain proposed. This section changes two things in it: who may write a grant or a withhold, and which workspaces a settlement checks. The pull request that adds it lands only on the operator's approval. The [decisions](4_decisions.md) hold the three standing rules it rests on.

### What happens today

Each row was run against the built CLI on 2026-12-27, in a disposable group with one colonel and two platoons, `site` and `docs`.

| Observed | Cause |
| --- | --- |
| A lieutenant whose `land` is withheld runs `grant revoke` on the withhold and is refused with `opening_colonel_required`. It then runs `grant add` for its own seat, and `grant check` allows it | `grant add` and `grant withhold` accept any joined seat. `grant revoke` and `house load` require the general or the opening colonel. One record has two write rules |
| A sergeant enters a `release` grant for its own seat. No withhold is involved, and `grant check` allows it | The same. A class whose default holder is the general is as closed as a withheld one, and an entry opens either |
| A lieutenant enters a grant for another lieutenant. No list marks it as anything but relayed | `self-entered` marks the seat that gains. It says nothing about who may write |
| A sergeant withholds `staffing` from the colonel's seat, and the colonel's default stops applying | A withhold is a write like any other |
| A request targets `site` and binds only `docs`. A lieutenant who holds the class in `docs` alone settles it. The `site` lieutenant, who held the request, gets no settlement mail | `--binds` replaces the default binding, so the target is bound only when the asker repeats it. Settlement and its mail read the binds and never the target |

One shift of the operator's is the evidence for what the rules below would cost. As read late in that shift, all 30 grants in the group were entered by the opening colonel, none for itself. It held no withhold. None of its 17 requests had a target outside its binds. The rules would have refused nothing that day.

### Who writes the authority record

The **keeper** of a group is the general, or the opening colonel acting for him. Two lists must not be read as one. The keeper check is asked today by `grant revoke`, `house load` and `request carry`. The **grant record** — the group's grants and withholds and the house catalog's entries and classes — is written today by `grant add`, `grant withhold`, `grant revoke` and `house load`. `request carry` asks the check but writes requests and mail only; it never writes the grant record. Under this proposal the keeper check is also asked by `grant add`, `grant withhold` and `request settle --general` on a request of class `grant`.

**Recommendation: one keeper, who never writes for itself.**

1. **One keeper.** `grant add` and `grant withhold` take the check `grant revoke` and `house load` have. Any other seat is refused with `opening_colonel_required`, and nothing is stored or mailed.
2. **Never for itself.** A seat's write is refused with `own_authority` when it would widen that seat's own authority. Formation asks what `grant check` answers for the writer before the change and after it, for every class, in every workspace of the roster, in `all`, and in each workspace an entry names before or after. It refuses when an answer that was a refusal becomes allowed, or stays allowed under a different entry. That covers `grant add` naming the colonel's seat or rank, `grant revoke` of a withhold that binds the colonel, and a `house load` whose catalog no longer holds one. The general makes these changes from a terminal.
   - **The seat's listed lines are not the test.** A colonel that serves the whole group lists one `all` line for a class. When a withhold for one workspace is removed, that line reads the same before and after, while `grant check` for the workspace turns from refused to allowed. Comparing the lists, as a grant write does today to decide who is mailed, would pass the change.
3. **Every write names its writer.** Who made a change, and whether from a terminal or as a relay, stays listable after the change stops applying. This holds for an entry, for a revoke, and for each entry a load adds or removes. The [history view](#grant-history) lists these records after revocation or replacement.

The three rules are one rule for the whole record. A room entry, a revoke and a catalog load are the same act, a change to who may settle, so they share the keeper, the own-authority refusal and the trace.

**What an entry may lift.**

| Writer | May its entry outrank a withhold? |
| --- | --- |
| The general, from a terminal | Yes, where the [precedence](#effective-authority) says |
| The opening colonel, for another seat or rank | Yes, where the precedence says. The colonel may already revoke a group withhold and load another catalog, so refusing the entry would move the same act to another command |
| The opening colonel, for itself | No (`own_authority`) |
| Any other seat | It writes nothing (`opening_colonel_required`) |

**What source an entry needs.** A seat must pass `--source`. The general at a terminal may leave it out and keeps the default: the stored source is his operator name. A supplied `--source` is trimmed, then validated only as text — non-empty and within the length limit — and stored without its leading or trailing whitespace. Formation authenticates no source in either case: it checks the writer and never the source. The only source it could verify is an act of the general at a terminal, and at a terminal he enters the grant himself. Fourteen of the 30 entries above cite a standing direction of an earlier day, so a rule that the source be a chat of the same day would have refused them.

**A seat the general tells directly.** A seat other than the colonel that is given authority in its own chat opens `request open --class grant`. The request goes up the [routing table](#request-routing-table) to the colonel, the general answers it once, and the colonel enters the grant with the request as its `--source`. Such a request opens and routes today.

**The answer to a `grant` request is gated by the keeper check.** Only the keeper records it: `request settle --general` on a request of class `grant` is refused for any other seat with `opening_colonel_required`. Without this the asking seat could relay the answer to its own request, and the colonel would read the settled request as the approval, as the [routing rules](#routing-rules) tell it to. The colonel's own `grant` request ends the same way as any grant for itself: the general enters it from a terminal.

**This narrows an approved point.** [Decided](#decided), point 2, lets a seat record a day grant for itself, marked `self-entered`. Under this proposal the colonel's entries for other seats still take effect at once, and an entry for the writer itself is refused. `self_entered` stays on stored records and in the JSON, and is false for every later grant.

| Command | Change | Refusal |
| --- | --- | --- |
| `grant add`, `grant withhold` | Run by the keeper only | `opening_colonel_required`, the existing code, naming the command |
| `grant add`, `grant revoke`, `house load`, run by a seat | Refused when it widens the writer's own authority | `own_authority`, new. One line of under 200 bytes naming the class and workspace, read by the refused colonel and by the general in its report |
| `request settle --general` on a request of class `grant` | Run by the keeper only | `opening_colonel_required` |
| `grant list --history` | Lists revoked and replaced entries with who removed them (built) | — |
| `grant check`, `house check`, `request settle` under a seat's own entries, `request reopen` | None | — |

**Passed over.**

| Alternative | Why not |
| --- | --- |
| Leave it: any joined seat writes, marked and logged | The mark is read after the decision it allowed, and it is absent when one seat writes for another |
| Guard the withhold only: an entry that outranks a withhold counts once the general confirms it | It stops the first row of the table above and none of the next three. For the colonel it is undone by `grant revoke` or a reload unless those are gated too. Its two sound cases are rules 1 and 2 |
| The general confirms every grant a seat enters | It reverses the approved point that a recorded day grant takes effect at once, which the shift above relied on 30 times, and it doubles his acts |
| A source Formation can verify | The verifiable source is his terminal act, which needs no relay. Reading a chat or a notes store ties Formation to a host or to an optional tool, and no machine can judge that his words meant the grant |
| A pending entry that the colonel confirms | The colonel would confirm another seat's report of his words. The `grant` request already carries that ask, on the path every other ask takes |

### Which workspaces a settlement checks

**Recommendation: a request binds its target.**

| `request open` | Stored today | Stored under this proposal |
| --- | --- | --- |
| Neither flag | Target: the asker's first workspace, or `all`. Binds: the target | The same |
| `--workspace site` | Target `site`, binds `site` | The same |
| `--binds docs`, no `--workspace` | Target: the asker's first workspace, or `all`. Binds `docs` | Target `docs`, binds `docs` |
| `--workspace site --binds docs` | Target `site`, binds `docs` | Target `site`, binds `site` and `docs` |
| `--binds docs --binds site`, no `--workspace` | Target: the asker's first workspace, or `all`. Binds `docs` and `site` | Target `docs`, the first one named. Binds `docs` and `site` |

- **The shipped help.** `request open --help` gives `--binds <WORKSPACE>` as "Workspace the decision binds, repeatable [default: target workspace]". The default applies only when the flag is absent. Once the flag is given, the list replaces the default, so the target is bound only when named, as the [authority reference](../../../plugin/skills/formation/references/authority.md) tells askers. The help does not say the target is kept when the flag is given, and it is not.
- **The proposed flag.** The target is always bound, and `--binds` adds workspaces to it. With `--workspace`, the target stays and each `--binds` value is added. With `--binds` and no `--workspace`, the first `--binds` value is the target and the asker's own workspace is not added. A target of `all` is bound with the rest, so `--workspace all --binds docs` now binds `all`, and settlement refuses it as `room_wide_binding`.
- **The proposed help.** `--binds`: "Workspace the decision binds, repeatable; the target is always bound [default: target workspace]". `--workspace`: "Workspace it concerns, or `all` [default: first assigned, else all; with `--binds` and no `--workspace`, the first `--binds`]". The build changes both strings and the help golden with them.
- **Settlement checks the target with the binds.** For a request opened under this rule the target is already among them. For one stored by an earlier build it is added at the check, so such a request cannot be settled past its target. Where that target is `all`, the request is refused as `room_wide_binding`, like any group-wide binding. The settlement mail is addressed over the same set, so the target's lieutenant hears of an earlier record too.
- **`--settle` follows the same rule,** so a seat cannot open and settle its own question about a workspace it holds nothing in.
- **Who hears.** Both settlement paths use the list in [Who hears a settlement](#who-hears-a-settlement), over the binds with the target, so the target's lieutenant is always in it. A listed seat is mailed only when it passes the eligibility test in [Which seats hear a settlement](#which-seats-hear-a-settlement).

| Command | Change | Refusal |
| --- | --- | --- |
| `request open`, with or without `--settle` | The target is stored among the binds. With `--binds` and no `--workspace` the first is the target. `--settle` mails the [settlement set](#which-seats-hear-a-settlement) | No new refusal |
| `request settle` | Checks the target as well as the binds, and mails over both | `not_authorized`, the existing code, which can now name the target. `room_wide_binding` for an earlier record whose target is `all` |
| `request show`, `request list`, `request pass`, `request carry` | None | — |

**Passed over.**

| Alternative | Why not |
| --- | --- |
| Leave it, and tell askers to repeat the target in `--binds`, as the shipped reference does | An instruction that a seat can skip guards an authority check |
| Check the target at settlement and leave `open` alone | It is right when the asker named the target. When the target was defaulted it checks a workspace nobody named: a lieutenant's question about another repository would need authority in its own as well, and a colonel's or major's, whose default target is `all`, could be settled only by the general. The record would still show binds without the target, and the mail would still miss the target's lieutenant |
| Refuse a `--workspace` that is not among `--binds` | The input has one sensible reading, and a refusal costs the asker a second call to say it |

### Which seats hear a settlement

Shipped, the [list](#who-hears-a-settlement) covers `request settle` and `settle --general`. `request open --settle` mails only the asker. The proposal gives every settlement path one set, and the table states the recipient behavior each path uses under it.

| Path | Shipped | Under the proposal |
| --- | --- | --- |
| One-step: `request open --settle` | The asker only. The write has no other recipient and tests no seat | The same set as a separate settlement, over the stored binds, which include the target. The asker comes first, and each other seat passes the eligibility test |
| Separate: `request settle` by a seat | The list over the stored binds, filtered by eligibility | The list over the binds with the target. For a request stored by an earlier build the target is added at the check, as the settlement check does |
| Relayed: `request settle --general` | The same as a separate settlement | The same as a separate settlement |
| Not covered: `request open` without `--settle`, `advise`, `pass`, `reopen`, `request carry`, grant changes | The holder or next holder; on a reopen, the general, the asker and the settling seat; no settlement mail on `carry`; the seats whose reach changed on a grant | Unchanged. None of them takes the list over the binds |

- **Eligibility.** A seat on the list is mailed only when it has an active seat record in the group, which is the test `active_seen` applies today. A retired seat, or one with no record, gets no mail. The test never blocks a settlement: a bound seat with no record leaves the settlement in place. The one-step path has no such test today and gets it under the proposal. Without the test, `send` refuses a recipient with no active record, and the whole `open` write fails.
- **One rule, more mail.** A one-step settlement reaches the same seats as a separate one. The colonel hears every one-step settlement, and so does each lieutenant and captain the binds name. That is more mail than the one-step path sends today. The alternative is in the table below.

| Alternative | Why not |
| --- | --- |
| Keep a one-step settlement asker-only | The one-step path is where a seat settles its own ask and no holder sees it. The target's lieutenant would then hear of a decision under its own workspace only when the settler uses `request settle`, and "the target's lieutenant is always in the set" would be false for one of the two paths |
| Mail the target's lieutenant alone on a one-step settlement | The shipped list is the one rule for who hears a settlement. A narrower list for one path would need its own rule, and the colonel would hear a separate settlement but not a one-step one |

### What the proposal leaves consistent

- **The routing table does not change.** Routing reads a seat's rank and parent. Neither change reads or moves a holder, and the request commands' routing code reads no workspace and no grant. No row of the golden changes.
- **The rule catalog needs two sentences changed when this is built.** [Rule catalog](../rule-catalog/2_design.md) §7 says a rule is recorded by the general or the seat in whose chat he said it, and calls that the grant's rule. `rule add` is won't-build, so no command changes; the sentence then points at the keeper. §3 lists what refuses a load whole, and gains `own_authority`.
- **Shipped text that changes with the build:** the grant and request sections of [usage](../../usage.md), the day-grant and raise-a-decision parts of the skill's [authority reference](../../../plugin/skills/formation/references/authority.md), including its `--binds` line that tells askers to repeat the target, and the help text of `grant add`, `grant withhold` and `request open` (its `--binds` and `--workspace` strings).

### Checks for the build

| Result | Check |
| --- | --- |
| A seat other than the keeper writes nothing | `grant add` and `grant withhold` by a lieutenant are refused with `opening_colonel_required`; the grant list is unchanged and no mail is sent |
| The colonel cannot widen itself | The colonel's `grant add` for its own seat and for its rank, its `grant revoke` of a withhold on the colonel, and its `house load` of a catalog without that withhold are each refused with `own_authority`, storing nothing. Each succeeds from the general's terminal |
| A withhold for one workspace is seen | With a sole colonel and a withhold of its `staffing` in `site` only, the colonel's `grant revoke` of it is refused with `own_authority`, although the colonel's listed lines are the same with and without it |
| A grant request is answered through the keeper | `request settle --general` on a request of class `grant` is refused for the lieutenant that opened it and succeeds for the colonel |
| A removed entry stays listable | After a revoke and after a load that replaces an entry, a list shows the entry, who removed it and whether from a terminal |
| The colonel still records for others at once | After the colonel's `grant add --to lieutenant`, `grant check` for a lieutenant exits zero with no further step |
| A request binds its target | `request open --workspace site --binds docs` stores both. `request settle` by a seat that holds the class in `docs` alone is refused and names `site`. After a settlement the `site` lieutenant has one mail |
| A defaulted target is not invented | `request open --binds docs` stores the target `docs` for a `site` lieutenant and for the colonel |
| An earlier record is checked for its target | A stored request with target `site` and binds `docs` cannot be settled by a seat that holds the class in `docs` alone |
| An `all` target is refused at settlement | `request open --workspace all --binds docs` stores `all` among the binds, and `request settle` refuses it as `room_wide_binding` |
| A one-step settlement mails the same set | `request open --settle --workspace site --binds docs` by a seat that holds the class in both: the asker, the `site` lieutenant and the colonel each have one mail for it |
| A bound seat with no record does not fail the write | The same open, with the `docs` lieutenant holding no active seat record, succeeds; the `docs` lieutenant gets no mail |

## Build

0. **The rule, before any code.** The routing table above and a hand-kept grants table go into the operator's copy of the skill, so the next formation day already sends asks to the chief. The commands then replace the hand-keeping.
1. **Classes, grants and the roster in the room.** The catalog file, roster version 2 and `roster apply`, the `grant` commands, the effective list, and the mail on a change. The authority reference keyed by class.
2. **Requests.** The store, the commands and their refusals, mail on each change, `carry`. The request rule in the role files, the records reference, start and close-out.
3. **Standing restrictions.** All versions retain withholds. Positive entries and custom rank holders are refused. Earlier versions accepted them.
4. **Notice.** The blocking announcement, per provider.

## Verification

| Result | Check |
| --- | --- |
| A grant changes what a seat settles | After `grant add --to chief --class direction`, `grant check` for the chief's seat exits zero; after `revoke` it is refused |
| The two fixed classes stay with the admiral | `grant add --class grant` and `--class credentials` are refused, with the house file loaded or not |
| An uncovered seat cannot settle | `request settle` by a chief with no covering entry is refused and names the holder; the request's state is unchanged |
| A captain's ask goes to the chief | `request open` from a captain seat stores the chief as holder and mails it, whatever the class |
| The admiral reads one list | With three open requests of which the chief can settle two, `request list --waiting admiral` shows one after the chief has acted |
| Decisions on his behalf are listable | `request list --settled-by <chief seat>` shows each settlement with its grant and limit; `reopen` marks one overturned and mails the admiral, and each joined seat among the asker and the settling seat, other than the admiral, once each |
| Seats learn of a change | A joined captain receives one envelope when a grant or a withhold changes its reach |
| An open request survives the close | After `request carry`, the request keeps its id and holder when the holder stays on the new roster; if the holder left, it goes to the chief of the asker's division in the new roster, or to the admiral when the asker is gone too |
| Fewer chats wait on the admiral | On the first formation day after phase 0, count the chats in which a seat ended a turn with a question for him. The day this was written the count was three |

## Concerns & Honest Limitations

Not verified by a check: that a holder judges a limit as the general meant it. The log shows the limit beside each choice so that he can see where it was read too widely. Formation also cannot tell the general from a session, because every seat runs as his user. A grant a seat recorded names that seat as its relay, is marked `self-entered` where the seat gains from it, and carries the same trust as any [relayed answer](#routing-rules).

The [proposal](#proposed-one-keeper-for-the-authority-record-and-bound-targets) does not lift these limits:

- **The colonel's entry for another seat is still its report of the general's words.** The keeper rule leaves one seat that can relay a grant. It does not check what that seat relays.
- **The keeper rule binds a session that holds a seat.** Formation still cannot tell the general from a session, so the rule stops a seat that misreads its authority and not a process that poses as him.
- **A grant given in another seat's chat waits.** It takes effect when the general says it to the colonel or enters it himself. How often he grants outside the colonel's chat was not measured; the one shift read had no such grant.
- **Any seat whose entries cover every bound workspace may still settle a request,** whether or not it holds it. The proposal changes which workspaces are checked and not who may be the one to settle.
- **A relayed answer is unchanged, except to a `grant` request.** Any seat the general told may still record his answer to a request with `request settle --general`, and any seat may `request reopen --general`. Both are marked as relayed, and neither reads a grant. They decide one request and change no entry, so `grant check` answers as before. That a seat can relay the answer to its own ask is the limit the routing rules already state, and it is outside this proposal.
- **The roster is outside the proposal.** A seat's reach comes from the roster: its workspaces, the platoons under a captain, and whether a colonel is the only one. Roster changes are made by the general or by a colonel of the group, not by the opening colonel alone, and no own-authority test runs on them. A group opens with one colonel, whose reach is already the whole group, so no roster change widens it. In a group that gains a second colonel, one of them could widen its own reach by a roster change. The test in rule 2 would apply to that write unchanged.
- **One reader of the grant record does not use the precedence.** A transfer between groups cites a grant and checks it with its own query. It can only refuse, and the proposal leaves it.
- **Checked on one shift.** The counts come from one group's grant and request lists. The group before it could not be read from the seat that wrote this.

## Task References

- Pull request #1105 proposed one keeper for the authority record and bound request targets.
