---
title: Formation — Delegated authority design
owner: claude
created_date: 2026-11-29
updated_date: 2026-12-20
status: Accepted
feature: delegated-authority
doc_role: design
summary: Authority classes, grants, request routing, settlement and the roster rules that support them.
---

# Formation — Delegated authority design

[Overview](1_overview.md) · [Decisions](4_decisions.md)

## Shape

Three records, kept together because each needs the other two: a request has a class, the class and the grants say who settles it, and the settlement names the grant.

| Record | Holds | Lives in |
| --- | --- | --- |
| Class | A named kind of decision and who settles it by default | A catalog file in the skill; a house file may add classes |
| Grant | A rank or seat, a class, a workspace, a limit, a lifetime | The room for a day grant. House files can only withhold. |
| Request | One ask: its class, options, recommendation, who holds it now, and how it was settled | The room |

### Classes

The catalog names the rows of today's authority table so that a grant can point at one. The default holders are today's.

| Class | Covers | Default holder |
| --- | --- | --- |
| `repair` | Retry a check, repair a session-owned pull request or, in repair mode, a red or conflicting one, clear an unambiguous pilot finding, file a fix or a friction | Sergeant; the captain where there is none |
| `ship` | Approve and ship a fix, an approved design, a non-breaking refactor, an improvement or a small scoped feature | Captain |
| `land` | Land a reviewed pull request | Captain |
| `staffing` | One reinforcement, up to a squad plus one lieutenant per workspace | Chief |
| `design` | Approve a design or a major feature | Admiral |
| `breaking` | A breaking change | Admiral |
| `direction` | Product scope, architecture, security, material cost, an irreversible action | Admiral |
| `release` | A release, a tag, publishing | Admiral |
| `operator` | A decision that needs the operator's identity, a routine change, a plugin install, starting a drain | Admiral |
| `override` | Put a tracker's operator override in front of one refused command, for an act in the seat's own rows | Nobody |
| `credentials` | Credentials and sign-ins | Admiral; never granted |
| `grant` | Giving or taking back authority | Admiral; never granted |

- **Two classes cannot be granted.** Either would let a seat widen its own reach. `formation grant add` refuses them, and a house file cannot change that.
- **A house file may add a class** for a decision this catalog does not name, such as a wording fix to documents several repositories share. It may not remove one.
- **A class is coarse on purpose.** A grant narrows it with a limit in words (below), so the catalog does not grow a sub-class for every case.

### Grants

```sh
formation grant add --to chief --class direction --workspace all \
    --limit "a setting inside one workspace that a later change can undo" \
    --for day --source "<chat and time the admiral said it>"
formation grant withhold --to captain --class land --workspace site --for day --source "<…>"
formation grant revoke <grant>
formation grant list [--seat <seat>] [--by <axis>] [--class <class>] [--workspace <workspace>] [--rank <rank>] [--origin <origin>] [--json]
formation grant check --seat <seat> --class <class> [--workspace <workspace>]
```

| Field | Meaning |
| --- | --- |
| `--to` | A rank or one seat. Any rank can hold a grant, the advisor and the aide included |
| `--class`, `--workspace` | What it covers. `all` (exact case) means every workspace in the room; any other name must be a workspace some seat is assigned through `workspace` or `workspaces` |
| `--limit` | A condition in words. The holder judges whether a request meets it, and the settlement shows the limit beside the choice |
| `--for` | `day` ends with the room: once `formation roster close` closes it, the day grant stops authorizing, so `grant check` answers `not_authorized`; `add`, `withhold` and `revoke` refuse with `room_closed`, and so do the request writes (`request open`, `advise`, `settle`, `pass`, `reopen`). Persistent delegation is unavailable. |
| `--source` | Where the admiral said it. The words themselves stay in the private store or the house file, never in this skill |

- **`withhold` narrows a default.** It is how a direction that takes a default away is recorded, such as one that leaves landing in a workspace to the admiral for a day: the same record as a grant, with the opposite effect.
- **Who enters a grant.** The admiral from a terminal, or the seat in whose chat he said it. A grant entered by the seat that gains from it is marked `self-entered` in every list.
- **Who revokes a grant or loads the house file.** The admiral from a terminal, or the room's opening chief ([formation-scale §3](../formation-scale/2_design.md)). Any other seat is refused with `opening_chief_required` and nothing changes.
- **A change is mailed.** `add`, `withhold` and `revoke` send one envelope to each joined seat whose reach changed, so no seat learns of it from a relay.
- **Grant writes need a known workspace.** `grant add` and `grant withhold` spell-check the workspace as `invalid_workspace`, then require `all` (exact case, the default when omitted) or a workspace some seat in the applied roster is assigned. Anything else is refused with `unknown_workspace`, the same rule and code as `request open`, and stores and mails nothing: a typo or an `ALL` case slip cannot look like a successful delegation. The `grant list` view filter below stays spelling-only and still accepts an unstaffed workspace.
- **House files can restrict authority.** Load a version 1, 2 or 3 catalog with `formation house load`. No catalog can extend authority. A room grant ends with that room, and a closed room accepts no grant or request write: its pending requests stay open in its record and `request carry` moves them to the next room.

A version 1 catalog can still declare classes and withholds.

```json
{
  "version": 1,
  "classes": [
    {"name": "wording", "covers": "A wording fix to shared documents", "holder": "nobody"}
  ],
  "grants": [
    {"effect": "withhold", "to": "captain", "class": "land", "workspace": "site",
     "source": "<…>"}
  ]
}
```

- **A class** has a `name`, `covers`, an optional `holder` (`admiral` by default, or `nobody`) and an optional `note`. It is granted, checked, listed and requested like a catalog class in that room, and it can never take the name of a catalog class.
- **An entry** has the grant's own fields: `effect`, `to`, `class`, `workspace` (default `all`), `limit` and a required `source`. Only `withhold` is accepted. Its lifetime is `standing`.
- **Refused whole, changing nothing:** a grant or withhold naming `grant` or `credentials` (`class_not_grantable`), a class that removes (`class_not_removable`) or reuses a catalog name (`class_exists`), an unknown class or holder, a version outside 1 through 3 (`unknown_grants_version`) and a malformed document (`invalid_grants_file`).
- **A load replaces.** It revokes the room's earlier house entries, stores the file's and mails each joined seat whose reach changed. The same file again changes nothing. Day grants are untouched, and `grant revoke` refuses a house entry (`grant_standing`).
- **Listing.** A house entry shows `standing` and the house file as its origin. The seat list marks it `house withhold`.

### Effective authority

`formation grant list --seat <seat>` prints what that seat settles now and where each line came from.

| When two entries disagree | The one that applies |
| --- | --- |
| One names the seat, one its rank | The seat |
| One names the workspace, one says `all` | The workspace |
| Room, house file, catalog | The room, then the house file, then the catalog |
| Same on all three | The later one; a `withhold` over a grant entered at the same time |

A rank grant reaches the workspaces its holder is assigned (`workspace` plus any `workspaces`), so a captain's `all` row covers each of that captain's own workspaces. A room's only chief serves the room: its rank row for `all` covers every workspace, whatever workspace its roster entry names, and `grant list --seat <chief>` shows it as `all`. That row is settlement authority: a request that reaches a chief under the roster-based routing rules can be settled under it whatever unit workspace the request targets. The routing table below decides who holds a request, so not every unit-workspace request lands with the chief — one opened by a lieutenant reporting to its captain is held by the captain.

**A chief's reach.** In a room with more than one chief, a chief settles only inside its reach: the workspaces of the seats whose `reports_to` chain leads to it (formation-scale design, §5). A room's only chief reaches the whole room, as above.

| Entry | Reaches |
| --- | --- |
| Rank `chief`, workspace `all` | Every chief, each inside its own reach |
| Rank `chief`, one workspace | The chief whose reach holds it |
| A chief's seat name, for `all` or one workspace | That chief, inside its reach |
| Catalog default `staffing`, or a house class held by `chief` | Every chief, inside its own reach |
| Rank `captain` and below, or their seats | Unchanged |

No chief reaches a workspace nobody is staffed beneath it in, nor `all` itself; a decision there is the admiral's. A grant to the seat `0-chief` reaches nobody in a divided room, because no seat has that name. `grant list --seat <chief>` lists each workspace of the reach where a room's only chief shows `all`, one line per class and workspace, and `grant check` decides by the same rule.

### Who settles a class

`formation grant list --by <axis>`, or any of `--class`, `--workspace`, `--rank` and `--origin`, prints what each seat in the applied roster settles or has withheld, grouped by the axis: `class` (the default), `workspace`, `seat`, `rank` or `origin`. `--seat` narrows it to one seat. It is the effective list of every seat read once, so the precedence above decides each line.

- **Scope.** A line's `workspace` is the workspace its entry was entered for, so a grant for `all` reads `all` on every seat it reaches. `applies_in` is the workspace the seat settles it in, which for a captain is its own. A catalog default has no entry and takes the workspace it applies in. `--workspace` keeps the lines whose `applies_in` is that workspace or `all`. A staffed seat's own rows are resolved in every workspace assigned through its `workspace` and `workspaces`, plus any other workspace named by a seat-targeted grant for that seat. For a workspace with no grant entered specifically for it, the view evaluates the seat there as `grant check` does: a seat-targeted grant for `all` appears with `workspace` `all` and `applies_in` set to the filtered workspace. An eligible rank grant for `all` can win in each assigned workspace and produce a row there, including a secondary assigned workspace that no grant names; that row has `workspace` `all` and `applies_in` set to the assigned workspace. A room's only chief has no staffed workspace to confine it, so its seat-targeted or rank grant for `all` is a room-wide row that the view retains with `applies_in` `all` under any filtered workspace, unless the chief has an entry for that workspace. In that case the view evaluates the chief in the workspace as `grant check` does and lists the winner of that evaluation: a row entered for the workspace if it wins, and otherwise the wildcard grant that still wins, with `workspace` `all` and `applies_in` the filtered workspace. A seat-targeted `all` grant therefore keeps `applies_in` `all` only while nothing is entered for the workspace; once a lower-precedence contender, such as a rank withhold for that workspace, exists, the same grant ID is listed with `applies_in` set to it. This holds for a well-formed workspace with no staffed seat as well. A chief in a divided room has no room-wide row: each of its lines has `applies_in` set to one workspace of its reach, and it has none outside it. With `--workspace`, each seat shows one winner per class, the entry `grant check` selects under the precedence above. An entry for the workspace replaces the seat's `all` line only when it wins that precedence: a seat-targeted `all` grant still beats a rank withhold entered for the workspace, and keeps `workspace` `all`. The class and `--origin` filters apply to the resolved winners, so an overridden entry cannot appear as effective.
- **Groups.** By class, groups follow the catalog order, then house classes, then classes only a grant names; `default_holder` is the class's catalog or house default, or `null` when the class has no catalog or house definition or when grouping by another axis. A class nobody settles is an empty group, unless a seat, rank, workspace or origin filter narrows the view. By workspace the `all` group comes first.
- **JSON.** `{"by", "filters", "groups": [{"key", "default_holder", "entries": [{class, seat, rank, seat_workspace, workspace, applies_in, effect, from, origin, grant_id, limit, self_entered}]}]}`.
- **Table.** One row per entry, the grouping axis as the first column; `FLAGS`, then `ORIGIN`, then `RANK` are left out first on a narrow terminal, except the axis column.
- **Output mode.** All three forms of `grant list` resolve the mode once: `--json`, then `FORMATION_FORMAT`, then the terminal. `--json` or `FORMATION_FORMAT=json` selects JSON for success and writes application refusals after argument parsing as JSON to stderr. In automatic mode, a piped refusal is JSON on stderr too; a refusal on a terminal is plain text. `FORMATION_FORMAT=human` gives a plain refusal even through a pipe. A nonempty list prints a table in non-JSON mode, whether stdout is a terminal or a pipe. An empty non-JSON list succeeds with empty stdout and a diagnostic on stderr; JSON mode emits the empty result as JSON.
- **Refusals.** An unknown class, rank or seat is refused. A workspace is checked by its spelling alone: anything other than `all` or 1 to 96 ASCII letters, digits, hyphens or underscores is refused as `invalid_workspace`. A well-formed workspace that no roster seat is staffed in is accepted, not refused; the view keeps the lines whose `applies_in` is that workspace or `all`: a staffed seat's seat-targeted grant for `all` with `applies_in` set to that workspace, and a room's only chief's room-wide rows with `applies_in` `all`. `--seat` with no other option is still the seat list.

The seat card's `settles` line is printed from this effective list at each `formation card show`, never copied from `grant list --seat` onto a card, and each role file's "You settle" section names the command instead of repeating a row.

### The roster in the room

A grant to a rank, and the path a request takes, need each seat's rank, workspace and parent. Today the room knows only seat names, and the roster is a comment on the chief's record.

- `formation roster apply --room <room> < roster.json` records each seat's role, workspace and `reports_to` in the room. `roster check` stays offline and unchanged.
- The roster format gains `reports_to` on a seat and the `advisor` role, as version 2. A version 1 file still checks.
- A seat's identity is the session that joined it, as for mail today.

### Requests

A request starts at a seat the admiral talks to: a captain, the advisor or the aide. Those are the chats where asks wait on him today. Where each rank's request goes is in the [routing table](#request-routing-table).

```sh
formation request open --class design --record <task or pull request> \
    --ask "<one sentence>" --option "a: …" --option "b: …" --recommend a \
    [--binds <workspace>]... [--blocking] [--after <request>]
formation request advise <request> --recommend b --note "<why>"
formation request settle <request> --option a [--note "<…>"]
formation request pass <request> [--recommend a --note "<…>"]
formation request settle <request> --option a --admiral --source "<chat and time>"
formation request reopen <request>
formation request list [--waiting <seat>|admiral] [--settled-by <seat>] [--since <time>] [--chief <seat>] [--json]
formation request show <request>
```

| Command | Effect | Refused when |
| --- | --- | --- |
| `open` | Stores the request (with every `--binds <workspace>`, defaulting to the target workspace) and mails its holder, as the [routing table](#request-routing-table) shows. `--settle <option>` opens and settles in one step, for a seat using a grant on its own question. `--after <request>` opens it as a follow-up to the ruling that stands on its record | No roster, unknown class, unknown workspace (`unknown_workspace`), a standing ruling on the record that `--after` does not name (`ruling_exists`), `--after` with no standing ruling (`invalid_after`), or a routing refusal (`chief_required`, `chief_ambiguous`, `request_parent_not_chief`, `request_parent_required`) |
| `advise` | Appends the recommendation to the record. While the request is open with a non-admiral holder, Formation mails that holder; it leaves the request's state and holder unchanged. No holder notice is sent for a settled or admiral-held request | — |
| `settle` | Records the choice and the grant that covers it (with several bound workspaces, the winning entry for each, sorted by workspace, as `settlement.workspaces`; a null `grant_id` is a catalog default, and the settlement's own `grant_id` is the lowest of them), and mails each joined seat among the asker, the captain of every bound workspace and the chief of every bound division once each (with the request id on the envelope; unjoined seats are skipped) | No entry covers this seat, class and every bound workspace. The refusal names who holds the class. A binding of `all` is refused as `room_wide_binding` |
| `pass` | Moves the request to its next holder, as the [routing table](#request-routing-table) shows | The caller does not hold it, or the table shows a refusal (request and mail unchanged) |
| `settle --admiral` | Records the admiral's answer with where he gave it, and mails the same recipients once each. Run by him, or by the seat he told | — |
| `reopen` | Marks a settlement overturned and returns the request to the admiral. It always mails the admiral, and mails each joined seat among the asker and the settling seat, other than the admiral, once each | The caller is a seat acting without `--admiral` |

The `all` refusal also applies to defaulted and older stored bindings, including records without a binding list whose target is `all`. They remain readable and the admiral can settle them; alternatively open a new request with concrete bound workspaces. Existing settlements remain unchanged. This avoids treating a room-wide grant as proof that narrower workspace withholds or limits were checked.

**Opening reads the rulings first.** In the same write transaction as the insert, `open` looks for requests on the same `--record` that are settled now. A settlement a `reopen` withdrew is not one, so that request does not block. The refusal comes before routing: it stores nothing, mails nobody and leaves the routing table unchanged. It prints the newest standing ruling, by settlement time, and `--after` must name that request; any other value is refused with `ruling_exists` again. With no standing ruling, `--after` has nothing to name and is refused as `invalid_after`. `--settle` does not skip the check. The stored request gains no field: the audit event of an open records the request `--after` named as a request id, set only once the check has matched it, and a refused open leaves the value redacted (STD-05 §R13). Audit rows from earlier builds read as before. The check matches the record text only, so a ruling filed under another record, or given in chat and not yet recorded, is not seen.

### Request routing table

The `request_routing_golden` test in `crates/formation/tests/request.rs` opens and passes a request as each seat through the built CLI and writes the result to `crates/formation/tests/goldens/output/request-routing.txt`. `scripts/check-request-routing-docs.py` runs in `make docs-check` and fails when the table below differs from that golden. After an intended routing change, run `make goldens UPDATE=1`, then `python3 scripts/check-request-routing-docs.py --write`. Other documents link here and do not restate it.

Each row is one seat. `reports_to` is that seat's parent in the applied roster: `none` for no parent, `chief` for the sole chief, `upper-chief` for a second chief above a chief. `request open` is the holder after the seat opens a request. `request pass` is the holder after the seat passes a request it holds. `refused <code>` leaves the request and mail unchanged.

<!-- request-routing:begin -->
| Seat | `reports_to` | `request open` holder | `request pass` holder |
| --- | --- | --- | --- |
| chief | none | `admiral` | `admiral` |
| chief | `upper-chief` | `upper-chief` | `upper-chief` |
| captain | none | `chief` | refused `request_parent_required` |
| captain | `chief` | `chief` | `chief` |
| advisor | none | `chief` | refused `request_parent_required` |
| advisor | `chief` | `chief` | `chief` |
| aide | none | `chief` | refused `request_parent_required` |
| aide | `chief` | `chief` | `chief` |
| lieutenant | none | refused `request_parent_required` | refused `request_parent_required` |
| lieutenant | `chief` | `chief` | `chief` |
| worker | none | refused `request_parent_required` | refused `request_parent_required` |
| worker | `chief` | `chief` | `chief` |
| sergeant | none | refused `request_parent_required` | refused `request_parent_required` |
| sergeant | `chief` | `chief` | `chief` |
| sentry | none | refused `request_parent_required` | refused `request_parent_required` |
| sentry | `chief` | `chief` | `chief` |
| specialist | none | refused `request_parent_required` | refused `request_parent_required` |
| specialist | `chief` | `chief` | `chief` |
| colonel (v2) | none | `general` | `general` |
| colonel (v2) | `general` | `general` | `general` |
| major (v2) | none | `colonel` | refused `request_parent_required` |
| major (v2) | `colonel` | `colonel` | `colonel` |
| captain (v2) | none | `colonel` | refused `request_parent_required` |
| captain (v2) | `colonel` | `colonel` | `colonel` |
| lieutenant (v2) | none | refused `request_parent_required` | refused `request_parent_required` |
| lieutenant (v2) | `captain` | `captain` | `captain` |
| lieutenant (v2) | `colonel` | `colonel` | `colonel` |
| sergeant (v2) | none | refused `request_parent_required` | refused `request_parent_required` |
| sergeant (v2) | `lieutenant` | `lieutenant` | `lieutenant` |
| sergeant (v2) | `colonel` | refused `request_parent_invalid` | refused `request_parent_invalid` |
| private (v2) | `sergeant` | refused `private_no_seat` | refused `private_no_seat` |
<!-- request-routing:end -->

- **Refusal codes.** `request_parent_required`: the seat has no `reports_to`. `chief_required`, `chief_ambiguous` and `request_parent_not_chief`: a request the table sends to the chief finds no chief, several chiefs with no explicit parent, or an explicit parent that is not a chief. In version 2 platoon-command groups, `colonel_required`, `colonel_ambiguous`, `request_parent_not_colonel`, `request_parent_invalid`, `private_no_seat` and `unauthorized_session` enforce the `sergeant → lieutenant → optional captain → colonel → general` and `major → colonel` routes, active generation-bound sessions, and former-parent refusal (`not_authorized`) when a platoon moves out of a company.
- **Version 2 platoon-command rules.** In version 2 groups (stored in the shared home store under group-scoped transactions), the operator identity is `general` (accepted on `--general` as an alias of `--admiral`). Built-in defaults are `repair` for `sergeant` (or `lieutenant` where no sergeant is staffed), `ship` and `land` for `lieutenant`, and `staffing` for `colonel`; `captain` and `major` hold no catalog defaults and settle only under explicit grants rechecked against current reach, limits and withholds. A company `captain`'s reach is strictly the workspaces of platoons currently reporting to it, so moving a platoon immediately strips former-parent authority even for seat grants. `private` holds no seat, mailbox or grant (`private_no_seat`). Cross-group `request carry` requires explicit named source and destination endpoints (`carry_endpoints_required` / `invalid_transfer`), never carries grants, and reassigns former-parent holders to the destination colonel or `general`. Identical request, receipt, grant or rule IDs in different groups remain isolated per group.
- **Recovery.** For `request_parent_required`, add the parent's seat name as `reports_to` on the seat in the version 2 or 3 roster. Ask the joined opening chief (the recorded applier while still a chief, otherwise the sole chief) or the admiral from a terminal to apply it with `formation roster apply --room <room> < roster.json`. With several chiefs and no eligible recorded applier, only the admiral from a terminal may apply it. Retry the refused command only after the roster has been applied.
- **`--settle` is not routed.** An authorized `request open --settle <option>` settles the asker's own question under its effective authority and needs no parent.

- **The asker reads the state, not the mail.** A message from another session stays a request and never an approval. A request in state `settled` is the approval: it names either the admiral's answer and its source, or a seat and a grant that `grant check` confirms.
- **A grant permits and never obliges.** A holder that is unsure passes the request up with what it found.
- **`--blocking`** means the asker's work has stopped. Everything else waits for the next batch.
- **A request's id names its room,** so one still open at close keeps its id when `formation request carry --from <room>` copies it into the next day's room. From a terminal, the admiral runs it. In a session, each room checks that session's local binding, which must hold that room's opening-chief seat; the seat names may differ between rooms. A valid nonreserved `--as <seat>` inside the session does not replace those bindings, while an invalid seat name or `--as admiral` is refused during argument validation before room authority is checked. With no session, a nonreserved explicit `--as <seat>` names the caller judged in each room and must name the opening chief joined to both. On a terminal, `--as admiral` is equivalent to omitting `--as`, so the caller is the admiral in both rooms. Each room keeps its own keeper check, and a refusal from the earlier room names nothing from it. A holder still on the new roster keeps it; if the holder left, it goes to the chief of the asker's division in the new roster (walking `reports_to`, or the sole chief in a one-chief room for an asker still on the roster). An asker who is now a chief counts as its own division chief, so the request stays with it even though no chief sits above it. It goes to the admiral when the asker is gone too or sits under no chief and is not one itself.

### Routing

| Seat | What it does with an ask |
| --- | --- |
| Captain, advisor, aide | Settles what its own entries cover. Opens a request for the rest and names the request in its turn end. It does not end a turn with a question for the admiral |
| Chief | Holds the requests the routing table sends it. Settles those its entries cover, citing the grant. For a design, an architecture question or a conflict between units, asks the advisor to `advise` when one is staffed. Passes the rest up, as the [routing table](#request-routing-table) shows, with one recommendation |
| Advisor, specialist | Advises on a request it is asked about. Settles only under a grant of its own |
| Admiral | Answers in any chat. The seat he tells records the answer on the request |

The admiral may still decide anything in any chat, at any time.

### What the admiral reads

- **One list.** `formation request list --waiting admiral` is everything that waits on him. The chief presents it at each wake and at the end of any turn he is in, each item with its options and one recommendation. The hand-kept lines on the chief's record go. Blocking requests come first. With several chiefs the list gains a `CHIEF` column, the chief of the asker's division from the roster, and `--chief <seat>` keeps one chief's part (see [formation-scale](../formation-scale/2_design.md)).
- **One log.** The same turn lists what was settled under a grant since the last time: the request, the choice, the seat and the grant. He overturns one with `reopen`. Formation undoes nothing; what was already done is undone by a new order.
- **Notice.** A `--blocking` request that reaches the admiral is announced at once through the host's notification where the chief's host has one. Everything else waits for the list.

A grant suits a class whose decisions a later change can reverse, because the log is read after the fact. `release` and the irreversible half of `direction` are poor candidates, and the catalog says so beside them.

### Formation authority and a tracker's roles

| | Formation authority | A tracker's role or capability |
| --- | --- | --- |
| Answers | Which seat may decide this kind of question | What a call may do to the tracker's records |
| Held by | A rank or a seat, per workspace, for a day | A session's connection and its configuration |
| Changed by | The admiral's grant, mid-shift | Configuration the operator edits |
| Enforced | By Formation on its own records; elsewhere by the seat keeping to its entries | By the tracker refusing the call |

- A call the tracker accepts is not thereby authorized, as today. A grant does not widen what the tracker accepts.
- A seat that settles a request and is then refused by the tracker reports the refusal. The `override` class is the only entry that speaks of a tracker privilege, and it is granted like any other.
- A tracker's own decision requests stay where they are. A Formation request about the same question points at it with `--record`, and the seat that settles one answers the other when its tracker capability allows.

### Skill changes

| File | Change |
| --- | --- |
| [Authority](../../../plugin/skills/formation/references/authority.md) | The table is keyed by class. The chief's line becomes: it holds `staffing` and what it is granted |
| Role files and seat card ([role references](../role-reference/1_overview.md)) | "You settle" names `grant list`. The captain, advisor and aide files gain the request rule; the chief file gains triage, the list and the log |
| [Records](../../../plugin/skills/formation/references/records.md) | Inside a formation an open item is a request. The decision tag is unchanged |
| Start and close-out | Start applies the roster, loads standing restrictions and carries open requests. Close lists the day's grants |
| Evaluation cases | A captain with an ask above its row; a chief with and without a covering grant |

### Compatibility

- A room with no applied roster refuses `grant` and `request` with `no_roster`. Mail, watches and hooks are unchanged.
- The new tables are added by append-only schema steps, and an older room file upgrades in place.
- A day's formation closes with its room, so no running seat holds a card from before the change.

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

Not verified by a check: that a holder judges a limit as the admiral meant it. The log shows the limit beside each choice so that he can see where it was read too widely. Formation also cannot tell the admiral from a session, because every seat runs as his user. A grant is a record with an audit trail and a `self-entered` mark, and carries the same trust as his relayed words do today.

## Task References
