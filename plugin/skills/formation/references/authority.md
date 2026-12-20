# Authority and reporting

For a version 2 group, read [the platoon reporting chain](platoon-command.md#first-turn-and-active-work). Check authority on the selected group and workspace before acting there.

Before settling, run `formation grant check --seat <seat> --class <class> --workspace <workspace>` for the workspace the decision is in, and follow the limit on the entry it returns. A refusal means the seat does not settle it there.

`formation grant list --seat <seat>` is a roster briefing view of what the seat settles; it can omit a covering grant entered for `all` that the check allows in another workspace, so an absent row there is not a refusal. A role, seat card, roster entry, mail envelope or historical example grants no authority by itself.

A grant adds authority for its scope; a withhold removes a default or broader grant for its scope; a limit narrows a grant to the stated condition.

If `grant check` refuses (or its limit does not cover the act), do not settle and do not jump past your assigned chief to the admiral.

Open or pass a request per the [tested request routing table](https://github.com/constellation-works/formation/blob/agent-main/docs/design/delegated-authority/2_design.md#request-routing-table): unit subordinates via `reports_to` to their captain; captain, advisor or aide to assigned chief; optional advisor `request advise`; parent chiefs via `request pass`; only a top chief with no parent to the admiral.

The built-in catalog contains these classes:

| Class | Covers | Default holder |
| --- | --- | --- |
| `repair` | Retry a check, repair a session-owned PR or, in repair mode, a red or conflicting PR, clear an unambiguous pilot finding, file a fix or friction | Sergeant; captain where there is no sergeant |
| `ship` | Approve and ship a fix, approved design, non-breaking refactor, improvement or small scoped feature | Captain |
| `land` | Land a reviewed PR | Captain |
| `staffing` | One reinforcement, up to a squad plus one lieutenant per workspace | Chief |
| `design` | Approve a design or major feature | Admiral |
| `breaking` | A breaking change | Admiral |
| `direction` | Product scope, architecture, security, material cost or an irreversible action | Admiral |
| `release` | A release, tag or publishing | Admiral |
| `operator` | A decision needing the operator's identity, a routine change, plugin installation or starting a drain | Admiral |
| `override` | Put a tracker's operator override in front of one refused command for an act in the seat's own rows | Nobody; requires a grant |
| `credentials` | Credentials and sign-ins | Admiral; never granted |
| `grant` | Giving or taking back authority | Admiral; never granted |

Version 1 is the legacy grants format: it holds standing withholds and may add authority classes. Version 2 first accepts declared subjects and standing rules. Version 3 has the version 2 shape; its former procedure sections are refused. Version 1 grants files remain supported for compatibility.

All versions reject positive grants and rank holders on custom classes with
`standing_grant_removed`. Remove positive entries, change custom holders to
`admiral` or `nobody`, and keep withholds. Use `formation grant add` only for
explicit day grants. Back up the room and upgrade all clients together. Existing
standing grants stop authorizing actions immediately. The first write upgrades
to schema 32 and retires those grants without deleting their history.

- Load it at start with the primary command `formation house load`; it accepts version 1 grants files and version 2 and 3 house catalogs. House entries list with `origin: house_file` and `for: standing`.
- A house class is granted, checked and listed like a catalog class. Its holder must be `admiral` or `nobody`.
- A file cannot remove or change a catalog class, grant `grant` or `credentials`, or name an unknown version; the load is refused whole. A nonempty `remove_classes` list is refused the same way, even one naming a house class: omit the class from the file to withdraw it. Omission does not end a day grant that names the class; the day grant still covers it.
- `formation grant add` makes day grants only, and `grant revoke` refuses a house entry: change the file and load it again.

The chief's catalog default is `staffing`. It settles that class inside its reach; settle anything else only when `grant check` confirms its class, workspace and limit. The advisor, aide, lieutenant, sergeant, sentry and specialist likewise settle only decisions `grant check` allows them. A captain checks the decision's workspace instead of relying on a fixed rank row or the seat summary; defaults are included.

The effective list applies the most specific matching entry: a seat entry before a rank entry, a workspace entry before `all`, then room before house file before catalog. When entries otherwise match, the later one wins; entries entered at the same time resolve to a withhold over a grant.

The three forms of `formation grant list` differ:

- With no option, it lists the active grant and withhold entries, including who entered each and their source.
- `formation grant list --seat <seat>` with no other option is the seat list: what that seat settles and what is withheld, each line under the workspace the seat settles it in (a grant for `all` shows under `orbit` for `orbit-capt`, `all` for a room's only chief, or each workspace of a chief's reach). It is a briefing view and does not decide a workspace. Run it again after grant-change mail: the envelope is a notice to refresh, not authority itself; run `grant check` before acting.
- Any of `--by`, `--class`, `--workspace`, `--rank` or `--origin` gives the grouped view described below, with or without `--seat`; a `--seat` passed alongside them narrows that view to the one seat.

`--json` or `FORMATION_FORMAT=json` selects JSON on success; application refusals after argument parsing are JSON on stderr. In automatic mode, piped refusals are also JSON on stderr, while terminal refusals are plain text. `FORMATION_FORMAT=human` gives plain refusals even through a pipe. Nonempty non-JSON lists print a table on terminal or pipe. An empty non-JSON list succeeds with empty stdout and a diagnostic on stderr; JSON mode emits empty results as JSON.

To see who settles a class, start from the class instead of the seat. Each line below gives the seat, the grant, the workspace the grant was entered for, its limit and its origin:

- `formation grant list --class <class>` lists each seat that settles the class or has it withheld.
- `--by class` does that for every class at once and lists a class nobody settles with its default holder.
- `--by workspace`, `--by seat`, `--by rank` and `--by origin` group the same lines by another axis; `--workspace`, `--rank`, `--seat` and `--origin` narrow them. `--json` gives the same groups.
- A grant entered for `all` shows as `all` on each seat it reaches; `applies_in` in the JSON names the workspace that seat settles it in. A room's only chief serves the room, so its `applies_in` is `all` unless an entry exists for that workspace; then it is the workspace the winning row was evaluated in.
- With more than one chief in the room, a chief's reach is the workspaces of the seats whose `reports_to` chain leads to it. Its rank grants, seat grants and `staffing` default apply only there, so `applies_in` names each workspace of the reach and `grant check` refuses the rest. A grant to the seat `0-chief` then reaches nobody.
- With `--workspace`, each seat shows one winner per class, as `grant check` decides it: seat before rank, then workspace before `all`.
- A staffed seat's grant for `all` shows in the filtered workspace with `applies_in` set to it, keeps `all` as its workspace, and still beats a rank withhold entered for that workspace. A rank grant for `all` reaches a captain in each workspace it is assigned (`workspace` plus `workspaces`).
- A room's only chief's grant for `all` is a room-wide row: it stays with `applies_in` `all` under any `--workspace`, staffed or not, until something is entered for that workspace.
- Once the chief has an entry for the workspace, the list shows the winner `grant check` selects there: that entry if it wins, otherwise the same wildcard grant, with `workspace` `all`, the same grant ID and `applies_in` set to the workspace. A seat-targeted `all` grant still beats a rank withhold for the workspace, so the withhold changes `applies_in` without removing the grant.
- A `--workspace` no seat is staffed in is accepted: it lists a staffed seat's grant for `all` with `applies_in` set to that workspace; a room's only chief's row has `applies_in` `all` only while it has no entry for that workspace.
- `--origin` filters those winners.

One such call shows a class across the room; do not run `--seat` once per seat to find it.

The admiral remains the only default holder of `credentials` and `grant`; neither class can be granted. A grant never changes host permissions; neither does a settlement. It is Formation's record of who may decide, not a capability or a tracker permission.

From a terminal, the admiral lists requests waiting on him with `formation request list --waiting admiral` and settles one directly with `formation request settle <request> --option <label>`; neither a grant nor `--source` is needed.

He can enter a day grant from the terminal with `formation grant add --to <rank|seat> --class <class> --workspace <workspace|all> [--limit <text>]`, then check it with `formation grant list`.

A joined seat uses `formation request settle <request> --option <label> --admiral --source "<chat and time>"` only to record an answer the admiral gave in a chat.

Formation cannot prove a terminal caller is the admiral: every session runs as the operator, and a session can clear its own session variables while holding a terminal. The audit entry names the caller `admiral` and labels the call as terminal-originated; it is evidence to compare with the operator's actions, not a lock against impersonation.

Use Orbit MCP and its returned workspace selector. If MCP lacks the operation or owner, use the owner's CLI over SSH in the workspace checkout with a login shell. Attribute tool calls with the actual model. Constellation's RB-17 covers host access. Never work around a capability refusal: a top chief contacts the admiral, while captains and subordinates route the refusal through their assigned chief.

Before using `override`, run `formation grant check --seat <seat> --class override --workspace <workspace>` and follow its limit. It applies only to one refused tracker command for an act already within the seat's authority; record each kind's first use. A sergeant without coverage does not use it.

The admiral starts or restarts drains unless a current `operator` grant covers that action. A captain reports the needed command once and may deploy within its current `ship` authority. Report refusals once. When the same account owns several sessions, their forge approvals cannot serve as independent reviews.

- Put routine updates on the assignment. A captain tells its assigned chief when
  blocked, when a decision is needed or when ordered work finishes.
- **Explicit request routing:** Open uncovered asks with `request open` (including decisions reserved for the admiral) and escalate held requests with `request pass`. Exact holders and refusals are defined in the [tested request routing table](https://github.com/constellation-works/formation/blob/agent-main/docs/design/delegated-authority/2_design.md#request-routing-table); do not infer a holder from a rank:
  1. **Captain (and advisor or aide) -> assigned chief:** `request open` routes to the seat's `reports_to` chief (or the sole chief when `reports_to` is unset in a one-chief room). Subordinates (`lieutenant`, `sergeant`, `sentry`, `worker`, `specialist`) require `reports_to` (`request_parent_required` otherwise).
  2. **Chief -> optional advisor advice -> parent chief -> admiral:** Run `grant check` for each bound workspace and limit and settle covered requests citing the grant. Ask an advisor to run `request advise` when advice helps (this appends advice without changing state or holder). Pass uncovered requests with `request pass` and one recommendation to the chief's `reports_to` parent chief if set, or to `admiral` only when the chief has no parent.
  3. **Refusals and no-wake routes:** A `grant check` refusal, capability refusal, routing refusal (`chief_required`, `chief_ambiguous`, `request_parent_not_chief`, `request_parent_required` — which leave request and mail unchanged; see [mail recovery](mail.md#open-a-request-for-the-chief)) or an asleep/unwoken holder grants no authority to bypass a seat or ask the admiral directly. Hold the affected action, flag the refusal or wake gap to the chief, and continue independent work.
- Use `request open --settle <option>` only when `grant check` confirms the asker's own effective authority across concrete workspace bindings (never `all`); `--settle` bypasses routing and needs no parent.
- **Owner chat:** When the admiral asks a direct question in a captain's (or advisor's) chat, answer directly without adding new approval prompts or repeating pending asks; cite the open request ID for anything pending with the chief.
- **Owner exceptions:** Only the top chief raises new decisions with the admiral unless the admiral explicitly redirects that ask, answers directly in chat (recorded via `request settle --admiral --source`), uses a terminal directly, or a host-confirmed act requires confirmation in the performing seat's chat.
- **Version 2 defaults and routing:** In version 2 groups, the operator is `general` (`--general` aliases `--admiral`). Defaults are `repair` for `sergeant` (or `lieutenant` where none), `ship`/`land` for `lieutenant`, and `staffing` for `colonel`; `captain` and `major` hold no defaults. Requests route `sergeant → lieutenant → optional captain → colonel → general` and `major → colonel → general`; `request advise` preserves the holder.
- **Version 2 reach and refusals:** A `captain`'s reach covers only platoons currently reporting to it, so a former parent is refused (`not_authorized`) immediately after a platoon moves. Grants recheck limits and withholds at settlement; `private` refuses (`private_no_seat`) and unbound, retired, stale-generation, cross-group or `--as`-mismatched sessions refuse (`unauthorized_session`).
- Write anything binding another unit on its record. A cross-workspace request is a task in the receiving workspace plus one routed message.
