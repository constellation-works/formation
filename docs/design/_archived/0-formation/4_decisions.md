---
title: Formation decisions
owner: codex
created_date: 2026-11-24
updated_date: 2026-12-21
status: Deprecated
feature: 0-formation
doc_role: decisions
summary: Standing Formation decisions and the dated directions for the watch-based draft.
---

# Formation decisions

## Workspace lineups are composed from units

### Context

The original eight named formations bundled a whole shift into one choice. Two
workspaces on the same shift could need different levels of coverage.

### Decision

Staff the chief and aide once. Choose a unit for each workspace, then name
any reinforcement separately. The [approved design](2_design.md#units)
defines the units and [reinforcement authority](2_design.md#delegating-and-reinforcing).

### Consequences

A captain can request another seat as the workspace load changes.
Cost: the chief has to choose and communicate a lineup for each workspace.

## Watch takes over timed reading

### Context

The standing reader woke a model on each interval, including intervals with no change. Probes can read the same sources from a process.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "yes you are right. anything being dealt by agents can be programmatically watched." A `formation watch` process does the timed reading. Sessions handle the resulting mail.

### Consequences

Cost: someone must configure probes and keep the watch process running for the workspace it covers.

## Chief work orders go to captains

### Context

Direct orders to every rank would give workers two sources of direction. Captains already own their squads' work.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "agreed. just captains will be fine, and they propagate orders downwards as needed." The chief sends work orders to captains. Its sends to other ranks beyond the chief–aide exchange are one-way announcements, such as close-out or refresh.

### Consequences

Cost: an order takes a captain hop before it reaches the worker.

## Lieutenants report to their captain

### Context

A sergeant could handle a lieutenant's reporting as part of routine triage, but that would put the sergeant in the lieutenant's reporting line.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat, answered "yes" when asked whether lieutenants should report to their captain. Each lieutenant reports to its own captain.

### Consequences

Cost: the captain directly handles lieutenant reports and any decisions those reports require.

## Aide routes are two-way with chief and captains

### Context

The aide can relay one way, or it can receive questions and answers from the top-level seats it supports.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "yes, bidirectional between aide and captains" and "I think just captains and chief will do for aide". The aide exchanges messages with the chief and captains and relays the operator's quoted direction or asks on his behalf.

### Consequences

Cost: messages between the aide and a squad's other seats take a captain hop. The aide's role is relay and assistance.

## Use a lower-cost wake target in busy workspaces

### Context

Routing every watch finding to the captain spends the larger model's turn and loads its longer context. A sergeant can handle routine findings.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "great idea" in response to using a smaller model as the wake target in a busy workspace and the captain in a quiet one. The [seat network](references/network.md#seat-network) shows the recipient order when a squad has a sentry.

### Consequences

Cost: the squad must staff and route to the sergeant for the lower-cost path, and decisions that need the captain still require an escalation.

## Staff the sentry as a dispatcher on request

### Context

A squad with several workers can benefit from human-language routing. A default timed reader would duplicate work the watch process already performs.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "there could be multiple sergeants or lieutenants. So, instead, captains and chief could request for aide unit, who will watch the mail box and direct the message to the appropriate unit within the squad." On its name: "then let's call it sentry. different role, different names". The sentry is an optional squad dispatcher staffed on request. The watch process owns timed probe reads.

### Consequences

Cost: a dispatched item can take an additional model turn. The detailed dispatch and return rules are [open](references/network.md#open-questions).

## Captain routes and staffing approval

### Context

Keeping every captain exchange through the chief adds a relay. Direct edges let a captain coordinate within its own squad and address its peers.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "Captains have bidirectional channels between their direct reports (could spawn sentry, lieutenant, or sergeant, upon approval granted from the chief or me), reporters, and other captains." A captain can start those direct reports once the chief or the operator approves the staffing.

### Consequences

Cost: the roster has to reflect approved additions so peers and reports can resolve the intended seats. The form of a cross-workspace ask is [open](references/network.md#open-questions).

## Move the chief's scheduled fallback into probes

### Context

The twice-hourly fallback used one full chief turn per check. A watch probe can surface changes from the underlying records.

### Decision

The operator, 2026-11-26 (UTC), in the chief's chat: "sounds good." He agreed to move the scheduled fallback check into probes that send mail on change.

### Consequences

Cost: the probes must cover the fallback's checks and expose failed reads. Their receiving seat is [open](references/network.md#open-questions).

## Keep JSON as the piped form of mail output

### Context

STD-01@6 §R9 says the piped form SHOULD be one tab-separated line per record. Mail's `join`, `who`, `send`, `inbox` and `ack` have printed one JSON document when piped since they shipped, and seats, briefs and hook launchers parse it (receipt IDs, `held`, message bodies and `seat_dir`). Mail also had no readable form for a terminal.

### Decision

The operator, in the task that added mail output modes, asked for human and JSON modes with the existing piped JSON kept as the compatibility form. Those five verbs keep one JSON document as their piped form and add a readable form on a terminal. `mail sent` keeps its tab-separated piped form. The mode resolves once: `--json`, then `FORMATION_FORMAT` (`auto`, `human`, `json`; unknown values mean `auto`), then terminal detection. This deviates from STD-01@6 §R9 only in the piped default of those five verbs.

### Consequences

Cost: a pipeline that wants fields from `who` or `inbox` reads JSON rather than `cut -f`. Revisit with a breaking-change notice under STD-01@4 §R35 if the piped default ever moves to tab-separated rows.

## The changelog carries no frontmatter

### Context

STD-09@6 §R15 asks every root Markdown document for `type` and `summary` frontmatter. §R20 says a change never edits `CHANGELOG.md`; it is compiled at release time.

### Decision

`CHANGELOG.md` stays without frontmatter, and `scripts/generate-docs-index.py` lists it under a fixed summary. This deviates from STD-09@6 §R15 for that one file so that §R20 holds.

### Consequences

Cost: the index text for the changelog lives in the generator, not in the file. Revisit when release compilation writes frontmatter.

## Formation is the channel, and adds or removes no node

### Context

The vision accepted on 2026-11-16 modelled Formation on the immune system: a trigger
opened an incident, a ladder of responders answered it, and one regulator granted and
withdrew capacity as the load changed. It was a direction, and each step of it needed its
own approval. The work has since been
shaped into layers, with Orbit and the layers below it starting and stopping work in
reaction to load.

### Decision

The operator withdrew that vision on 2026-12-06. The immune-system picture no longer
fits; the fitting one is the cortex of a system. Nodes are not added or pruned in reaction
to events, which is what Orbit and the layers below do. A node is added on purpose, for a
new tool or a new endeavour, by the operator or the advisors. The operator's own wording is
kept in the private record.

Formation carries directives, requests and information between the nodes that exist. It
does not add, remove, start or stop a node. A proposal that has Formation staff or shed
seats in reaction to events is outside its design. The earlier vision was deleted from
[3_vision.md](../../platoon-command/3_vision.md), not kept beside the new one.

### Consequences

A feature that tunes what flows between nodes belongs here. A feature that changes how
many nodes there are belongs to Orbit, or to the operator and the advisors.
Cost: the earlier proposal's parts that did not depend on the analogy, an after-action at
every close and a shelf of playbooks keyed by kind of incident, lose their written home.
They remain in the history of `3_vision.md` and need a new proposal to return.

## The local runtime chokepoint deviates from STD-02@14 §R54 until it converges on the shared kit

**Principles:** CP-3 over CP-4: a single verifiable chokepoint now rather than a premature migration onto a kit that lacks Formation's stages.

**Code anchors:** `crates/formation-core/src/runtime/exec.rs::exec`

### Context

STD-02@14 §R54 requires a project on the shared kit crates to use `cw_app::App`
and `cw_app::exec` as its runtime unit and to define no chokepoint or app trait
of its own; a stage the kit lacks is added to the kit. An existing project that
does not conform records a deviation until it converges.

Formation adopted STD-02@14 with frozen delivery #342, and its runtime predates
that adoption. Formation already uses the shared kit (the workspace pins
`cw-app`, `cw-base`, `cw-cli`, `cw-fs` and `cw-sqlite` to one satellites
revision in `Cargo.toml`, and `ARCHITECTURE.md` records the kit in the layering
rules), so the kit half of the rule holds. The runtime half does not:
`crates/formation-core/src/runtime/exec.rs` defines its own `App` trait
(`preflight`, `room_access`, `audit`/`admiral_audit`, `run`, `target`) and its
own `exec` chokepoint, which builds each command's `Ctx` by calling composition
(`compose_join`, `compose_existing`, `compose_optional_seat`,
`compose_optional_member`, `compose_hook`) instead of running against a
kit-owned generic state. The kit's chokepoint is generic over the program's
state, constructs nothing, and audits to `<root>/audit.jsonl`; Formation's
composes room and mail context and records audit outcomes through `AuditGuard`
inline. The pinned canon rationale names Formation's exact architecture, so
this is a known transitional divergence.

### Decision

This records the explicit deviation from `STD-02@14 §R54` for the existing
local runtime, listed under `[[adopt.deviation]]` in `canon.toml`, until it
converges: `runtime::exec` stays the single chokepoint, and convergence means
moving Formation's apps onto `cw_app::App` and `cw_app::exec`, adding any stage
the kit lacks (room composition, admiral-aware audit) to the kit rather than
extending the local trait. Frozen delivery [#342](https://github.com/constellation-works/formation/pull/342)
re-vendored the adopted canon, including STD-02@14, and synchronized the managed
instruction block.

### Consequences

The effective runtime is unchanged by this record. Every subject app implements
the local `App` contract once and its public entry point forwards to
`runtime::exec`; nothing but the chokepoint calls an app's `run`, and audit
outcomes are recorded through the guard the chokepoint holds. The existing
dependency and audit guarantees stay machine-checked:
`scripts/check-dependency-direction.sh` fails when `runtime/` imports an app
and when an app's entry point does not forward to `runtime::exec`, so the one
local chokepoint remains verifiable until it moves into the kit.
Cost: the local trait and chokepoint remain until the kit supports Formation's
stages; touching this area for unrelated work does not itself trigger the
migration.

## STD-07 is declined: formation renders no screen

**Recorded:** 2026-12-09 · the format-2 Canon profile

**Principles:** CP-4 over CP-3: a standard that binds no file here costs a reader its rules for nothing.

### Context

Canon format 2 records the repository's profile and each standard it does not
adopt. Formation is a command-line tool with Rust source that runs watches and
hooks as a local service and keeps a record store, so its profile is `cli`,
`rust`, `service` and `stateful`. The one active standard it does not adopt is
STD-07 (UI/UX). Formation renders no screen, and no tracked file matches
STD-07's `binds` globs (no `**/*.css`, `**/*.html`, `**/*.tsx`, dashboard or
site assets). The alternative was to adopt STD-07 and carry its UI rules and
their checks with nothing to apply them to.

### Decision

The profile is `cli`, `rust`, `service` and `stateful`; `ui` is not declared.
STD-07 is declined at version 20 in `canon.toml`. That file registers three
deviations from adopted rules under `[[adopt.deviation]]`, each a waiver with
its kind, scope and anchored decision: the local runtime chokepoint from
STD-02@14 §R54, the JSON piped default of the five mail verbs from
STD-01@6 §R9, and the changelog's missing frontmatter from STD-09@6 §R15.
Each deviation this file records has its entry there, so the manifest's count
is the count of deviations recorded here.

### Consequences

- Formation adds STD-07 and the `ui` key if it ever renders a screen; the
  decline is listed for review when STD-07 changes in a part that would bind
  the repository.
- Cost: a screen added without revisiting this entry would go unchecked until
  `canon status` reports the decline due.

## Standing grants load without an approval digest, deviating from STD-05@1 §R21

**Superseded by:** [Retire standing grants and the STD-05 R21 waiver](#retire-standing-grants-and-the-std-05-r21-waiver)

**Code anchors:** `crates/formation-core/src/app/grant/load.rs::load` at
revision `79387b58957ddeb6f07b040c9e3b8826720988af` (historical: house catalog
versions 1–3, until standing grants were retired on 2026-12-14).

**Principles:** CP-1 over CP-2: without a verifiable caller, a digest would offer false assurance as an approval safeguard.

### Context

STD-05@1 §R21 says a grant must bind to a digest of the approved content. The
security review of 2026-12-04 found that `formation house load` stores a
grants file as standing house grants without checking
any approval of those bytes. The design says the admiral approves the file as
a diff in his own repository, which the binary cannot read.

A digest check needs an approval record that only the admiral can write.
Formation cannot prove that a terminal caller is the admiral
([authority reference](../../../../plugin/skills/formation/references/authority.md)):
every session runs as the operator account and can clear its own session
variables. An approval record written from a terminal would therefore guard
nothing. A signed commit verified against a pinned signer outside the room
would work, but it adds key management for a file whose changes already
reach the admiral as a git diff.

### Decision

The admiral accepted the risk within Formation's cooperating-room model
(`req-g-15-299df4ef3f249be2fc50e169aea890a0`, option c, recorded 2026-12-10).
Grants files load without an approval digest, and the finding's task is
rejected. This deviates from STD-05@1 §R21 for standing grants only. Day grants
keep their `source` and `self-entered` marks.

### Consequences

- An unapproved or edited grants file that a seat loads takes effect as
  standing authority. The audit entry and the git history of the operator's
  grants file are the evidence to check after the fact.
- Revisit when Formation gains a caller identity that a session cannot forge,
  such as an operator-only signer or a separate account for the admiral. At
  that point the loader can verify a digest at no extra cost to the admiral.

Cost: at revision `79387b58957ddeb6f07b040c9e3b8826720988af`, for house catalog
versions 1–3 until standing grants were retired on 2026-12-14, `load` accepted
positive entries as standing grants. An unapproved or edited grants file loaded
then could take effect as standing authority. `load`
(`crates/formation-core/src/app/grant/load.rs:161–179`) inserted room rows
carrying effect, target, class, workspace, limit, source, loader and timestamps
via `GrantMut::insert`
(`crates/formation-store/src/repository/grant.rs:108–131`); those room records
show what took effect, with the positive fixture and listed metadata covered by
`load_stores_house_entries_listed_below_a_day_entry_and_above_the_catalog`
(`crates/formation/tests/grant_load.rs:164–205`). The `load` audit input itself
was redacted (`crates/formation-core/src/app/grant/mod.rs:286–289`), so exact
approval of the loaded bytes stayed unverified; the audit entry and the
operator's grants-file git history were the only after-the-fact evidence of
approval. The admiral accepted that risk.

Current behavior: house catalogs refuse positive standing grants with
`standing_grant_removed`; only explicit day grants added with `grant add` can
extend the built-in defaults. `load_stores_house_entries_listed_below_a_day_entry_and_above_the_catalog`
covers the refusal for catalog versions 1–3.

## Retire standing grants and the STD-05 R21 waiver

**Principles:** CP-1 over CP-9: a standing grant that no verified approval backs lets a seat act beyond the admiral's decision; only an explicit day grant can extend authority now.

### Context

The previous decision allowed a catalog diff to authorize persistent grants without
a verified approval digest. The alternative was to keep that exception until the
caller identity the previous decision named, an operator-only signer or a separate
account for the admiral, existed. That exception ended on 2026-12-14.

### Decision

A house file can restrict authority and define procedures. It cannot delegate
authority to a seat or rank. Only explicit day grants can extend the built-in defaults.

### Consequences

All catalog versions reject positive grants and rank holders on custom classes.
Old rooms ignore these delegations even before migration. Schema 32 records the
retirement of positive standing rows and changes custom rank holders to nobody.
Day grants, withholds, rules and procedures survive. Upgrade every client of a
shared room together to prevent an older client from applying the previous policy.

Cost: a seat that held authority through a standing grant loses it at upgrade and must be given a day grant, which has a lifetime; every client of a shared room must upgrade together.

Superseded in part, 2026-12-19: seat procedures were removed, so a house file no longer
defines procedures and a version 3 catalog that carries them is refused. The rest of this
decision stands. See [Seat procedures are removed at once](#seat-procedures-are-removed-at-once-deviating-from-std-017-r35)
and the archived [seat procedures design](../seat-procedures/1_overview.md).

## Seat procedures are removed at once, deviating from STD-01@7 §R35

**Code anchors:** `crates/formation/src/command/roster/close.rs` and
`crates/formation-core/src/app/grant/house.rs::decode`.

### Context

STD-01@7 §R35 keeps a removed flag or config key accepted for one release, as an
alias or a warned no-op, before it becomes a usage error. Release 0.6.0 shipped the
`formation procedure` command group, four `roster close` flags (`--handoff-owner`,
`--handoff-reason`, `--unresolved`, `--next-action`), the version 3 house catalog keys
`procedure_steps` and `procedures`, and the procedure fields of `status`, `roster close`
and `house check`/`house load` JSON (STD-01@7 §R10). Formation is in maintenance mode,
and the admiral approved removing seat procedures on 2026-12-19. Every recorded room
(g-18 to g-22) has zero audited procedure actions.

A warned no-op `--handoff-owner` would close a room whose caller meant to record an
incomplete handoff as a clean close. A no-op catalog key would drop duty definitions
the operator thinks are loaded.

### Decision

0-chief settled `req-g-22-a6bf193711c019902fa4163a2d70c4a6` (option `deviate`, under
the day design grant, 2026-12-19). The removal happens in one release, without the
warned no-op period. Each removed surface is refused, never silently ignored. The
command and flags exit 2 as usage errors. A catalog carrying either key is refused
whole with `invalid_grants_file`. The JSON fields are dropped. The release notes
state the removal and its migration.

### Consequences

- A script that passes the removed flags or calls `formation procedure` fails
  loudly at once instead of warning for one release.
- A house catalog with procedure sections must have them deleted before the
  next `house load`.
- The procedure tables stay in the room schema, inert, because migrations
  are append-only.
