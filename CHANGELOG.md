# Changelog

## Unreleased

### Added

- `formation duty check`, `formation duty list` and `formation duty show <global|rank>` validate and read duties from `duty.toml` in the Formation home, offline and without a group or database. `[duty.global]` is required, other tables use full rank names, and each sets optional `starting`, `during` and `closing` text that a rank receives after the global text; blank text adds nothing. `duty check --json` returns the exact text and its SHA-256 digest. Duty text is inert and grants no authority.
- `formation init` creates an example `duty.toml` in the Formation home when none exists and never replaces an existing one; its report lists the file as `created`, `unchanged` or `preserved`.
- `formation --cli-version 2 group add --attempt <key> [--scribe-id <id>]` opens a group from a platoon plan on stdin (see `examples/plan.json`). It validates the plan and one read of `duty.toml` first, then records the group, the exact duty text and digest, the planned seats and their pending host starts in one transaction; repeating the attempt returns the same group from that snapshot. `group check` validates a plan offline, `group apply --revision <n>` previews a full plan and commits it with `--confirm`, and `group update --revision <n>` changes the title or suspends and resumes a group while keeping its seats, claims and history.
- `formation --cli-version 2 group start <group> [--seat <seat>]...` picks up planned seats through a per-provider host adapter, `formation-host-<provider>` on `PATH`. Before launching a seat (`start`) or checking a hand-joined seat (`status --session`), it records a fresh start token and the expected occupant generation before running the adapter outside any database lock; a `status` retry for a `starting` seat reuses the stored token, and `rename` sends the session and title with no pre-call start record. Only a session with the planned provider, model and effort binds the seat, together with its session route and occupant generation; Formation never substitutes a provider or model. An interrupted start is reconciled by its token before any relaunch, a seat with no adapter stays a pending manual start, chats get one `[<group>]` title prefix and an unavailable rename is reported once. `--replace --generation <n>` hands a seat to a new session from the seat's own session, the colonel or the general; the replaced session can no longer write, deliver hooks or rejoin.
- `formation --cli-version 2 unit add <platoon|squad> <id>` and `formation --cli-version 2 unit retire <platoon|squad> <id> --confirm` add repository platoons (attack with LT + initial sergeant; defend with LT alone), reinforce platoons with disjoint feature squads (recording reason, disjoint scope, exit condition, superior consolidation via `--via`, and up to two same-family private helpers without allocating Formation seats; idempotent on replay), and permanently retire units with confirmed pickup of remaining claims, verified evidence, worktree and helper results without touching seat folders or artifact authors while refusing abandonment, removal of the last required attack squad, and reactivation of retired IDs. The first write upgrades `formation.sqlite3` to schema 10 -> upgrade every client of a Formation home together.

### Changed and fixed

- `formation --cli-version 2 mail join` refuses a seat whose host start is pending (`start_pending`) and an online seat held by another session (`seat_occupied`).
- `formation rank show` lists `duty` rather than the removed `procedure` among each rank's eligible commands.
- Overlapping `formation --cli-version 2 group start` runs, with or without `--replace`, no longer launch one seat twice. The run sending a seat's adapter requests holds the advisory lock `starts/<group>/<seat>.lock` in the Formation home; another run returns that seat as `uncertain` (`reason: start_in_flight`) and the in-flight request keeps its token.

## 0.6.0 - 2026-12-17

This release fixes two security advisories, signs releases with a new key, binds each
signed checksum manifest to its release tag, retires standing grants from house catalogs
and quotes message text in hook deliveries. Every install must be reinstalled once,
because 0.5.0 cannot verify this release. Pre-1.0, so the minor bump marks the breaking
changes listed first.

### Security

- Fixes [GHSA-xr3g-wjch-c2gr](https://github.com/constellation-works/formation/security/advisories/GHSA-xr3g-wjch-c2gr): `formation update`, `install.sh` and the `@orbit-tools/formation` installer now require the signed checksum manifest to name the selected release.
- Fixes [GHSA-4w6g-79vf-29mr](https://github.com/constellation-works/formation/security/advisories/GHSA-4w6g-79vf-29mr): hook deliveries keep message text apart from the lines that name its sender, and show control and bidirectional characters as escapes.
- Reinstall every Formation install once with this release's `install.sh` or `npm install -g @orbit-tools/formation@0.6.0`; `formation update` from 0.5.0 refuses this release (see Breaking).

### Breaking

- Releases are now signed with `formation-release-key-2` (RSA 3072-bit, DER SHA-256 fingerprint `5dcd1704b271140cff6995995bac8cb2753e5d512f1b60bf94c3c609ce1e80c7`), replacing `formation-release-key-1`. `formation update` and `install.sh` from 0.5.0 trust only the old key and refuse this release -> reinstall once with this release's `install.sh` or `npm install -g @orbit-tools/formation@latest`, check the fingerprint, and use a constellation CLI release that trusts the new key before installing Formation through it.
- `formation update`, `install.sh` and the `@orbit-tools/formation` installer now require the signed checksum manifest's first line to name the selected release, which every release through 0.5.0 lacks -> target 0.6.0 or newer; to stage an older release, follow the verified staging steps in RELEASING.md.
- House catalogs (`formation house check`, `formation house load` and `formation grant load`) refuse positive grants and rank holders on custom classes with `standing_grant_removed`, existing standing grants stop authorizing actions, and the first write upgrades a room to schema 32, which retires them and keeps their history -> back up the room, remove positive entries, set custom class holders to `admiral` or `nobody`, keep withholds, use `formation grant add --for day` for explicit grants, and upgrade every client of a room together.
- Hook deliveries put every line of message text behind `> `, show control, line-separator and bidirectional characters as escapes such as `\u{1b}`, and show a message too long for the client's limit as its header line and a pointer to `formation mail inbox` -> read message text after `> ` in anything that parses hook output, and read long messages with `formation mail inbox`.

### Changed and fixed

- The terminal admiral can close a room with closing duties when no opening chief keeps it. Its `formation roster close` now opens the closing phase, lists the pending duties in `closing_duties_pending`, and records an incomplete-close handoff with the close, where it refused with `procedure_refused` before.
- `formation request carry` from a known session is judged by that session's seat in each room, and ignores `--as` there.
- The admiral's terminal `formation roster close` and procedure handoff are recorded in the room audit trail with their outcome and terminal provenance.
- Human mail, request and status output show control characters in seat-written text as visible escapes, such as `\r` and `\u{1b}`.
- The release publish job runs in a `release` environment that admits only `v*` tags and waits for the operator's approval, and CI checkouts no longer keep the job token.
- Usage, design and skill guidance now match current request carry, close-out authority, specialist roles and CLI usage errors.

## 0.5.0 - 2026-12-14

Shifts can now track opening, standing and closing seat procedures in a version 3 house
catalog, with closing duties gated on room close or an explicit handoff. Room-wide
administration now requires the room's opening chief or the admiral from a terminal,
house and grant catalogs accept TOML as well as JSON, and release checksums are signed
with a pinned key verified by `formation update` (including `@orbit-tools/formation`
installs, which now update in place without invoking `npm`), `install.sh` and the npm
installer. Pre-1.0, so the minor bump marks the breaking changes listed first.

### Breaking

- `formation roster close` now enforces closing duties from a version 3 house catalog and returns `closing_duties_pending` when closing duties remain unsatisfied -> complete, verify or waive each duty before closing, or pass `--handoff-owner`, `--handoff-reason` and paired `--unresolved` / `--next-action` flags (or record a handoff with `formation procedure handoff`).
- Room-wide administration (`roster apply` replacing an applied roster, `house load`, `grant revoke`, `roster close`, and `request carry --from <room>`) now requires the room's opening chief (in both rooms for `request carry`, judged per room) or the admiral from a terminal, returning `opening_chief_required` otherwise -> run room-wide administrative commands from the opening chief's session or from a terminal as the admiral.
- `formation roster close --json` adds `outcome`, `handoff_owner` and `unresolved`, and `formation status --json` adds top-level `procedures` and `handoff` fields (while human `formation status` displays procedure and handoff summaries when present) -> allow those fields in strict JSON decoders.
- `formation update` (including binaries inside `@orbit-tools/formation`), `install.sh` and `@orbit-tools/formation` now require and verify the detached RSA PKCS#1 v1.5 / SHA-256 signature on `formation-checksums.txt` against pinned key `formation-release-key-1`, and `formation update` no longer runs `npm` (replacing npm-installed binaries in place and reporting `would_replace` or `replaced` with `owner: "npm"`, while `would_npm_install`, `npm_installed`, `update_npm` and `update_npm_verify` no longer occur; `formation update` and `install.sh` require `openssl` on `PATH`) -> install `openssl` before using `formation update` or `install.sh`, target a signed release (`0.5.0` or newer), and update any scripts matching `formation update --json` actions or error codes.
- Room database migrations 29 through 31 add secondary seat workspace assignments (`roster_seat_workspace`) and seat procedure persistence (`procedure_catalog`, `procedure_step_def`, `procedure_step`, `procedure_binding`, `seat_incarnation`, `procedure_phase_run`, `procedure_attempt` and `procedure_handoff`) -> back up the room before upgrading, keep the backup for rollback, and upgrade all writers together.

### Added

- Seat procedures and reloadable version 3 house catalogs: declare opening, standing and closing procedures alongside grants and rules in `formation house check` and `formation house load`, inspect duties with `formation procedure list`, `show` and `report`, record outcomes with `formation procedure verify`, `waive`, `block` and `handoff`, and surface unresolved handoff items on seat cards and room status.
- `formation house check`, `formation house load` and `formation grant load` accept TOML input in addition to JSON.
- Signed release checksum manifests (`formation-checksums.txt` and `formation-checksums.txt.sig`) verified against pinned key `formation-release-key-1`, alongside automated verified release publication and promotion scripts (`scripts/publish-release.sh`, `scripts/check-promotion.sh`, `scripts/verify-release-ci.sh`).
- Terminal admiral support for `formation roster apply` and `formation roster close`, plus proactive coordination guidance in the Formation skill with suppression of unanswered repeat offers.

### Changed and fixed

- `formation init` and `formation update` preserve distinct skill receipt entries and latest digests across partial runs and retries, refuse unsafe hook permissions without aborting unrelated targets, report refused provider counts clearly and bound child waits cleanly; `formation update` uses the same signed in-place binary replacement flow for both standalone and `@orbit-tools/formation` installs.
- The Antigravity provider reference passes the session-title CSRF header via `curl -H @-` on stdin and skips retitling when `ANTIGRAVITY_CSRF_TOKEN` is unset.
- `formation watch` replaces failing watches cleanly without leaving stale entries; probe tests close file handles cleanly on macOS.
- Roster, grant and request handling includes secondary seat workspaces in house loads and cross-division request descriptions, distinguishes missing-workspace duties on handoffs and status, and keeps procedure history fixed for closed rooms.
- Shared `cw-*` kit dependencies now resolve from the published Satellites `0.1.0` crates on crates.io.

## 0.4.0 - 2026-12-12

A shift can now split work across peer chiefs. Each chief sees the requests in
their division, and a decision can bind several workspaces at once. Seat cards
give each session its brief, reporting line and routes.

### Upgrading from 0.2.0

The 0.3.0 release stayed in draft. This version includes its changes, including
`formation init`, verified updates, the version 2 house catalog and the advisor
role. The room schema advances from 25 to 28, including the rule catalog in
step 26. Read the 0.3.0 breaking changes below before upgrading. Check chief grants
scoped to `all`, validate the house file and select `--json` explicitly in scripts.

### Breaking

- A seat can no longer settle a request that binds `all` -> leave the existing request for the admiral to settle, or pass a separate `--binds` for each concrete workspace where the seat holds authority.
- In a room with several chiefs, a chief's `all` grant stops at the workspaces staffed under that chief (a sole chief keeps room-wide reach) -> check reporting lines with `roster show` and effective grants with `grant list --seat <chief>`.
- Opening another request on a record with a standing ruling now returns `ruling_exists`, including `request open --settle` -> review the standing ruling and pass `--after <request>` with its ID for an intentional follow-up.
- Successful request JSON outputs (`request show`, `request list`, `open`, `pass`, `settle` and other record payloads) now include `binds`, multi-workspace delegated settlements include `settlement.workspaces`, divided-room `request list --json` rows add optional `chief`, and divided-room `request list` human output inserts a `CHIEF` cell after `HOLDER` (shifting later piped tab-separated columns) -> allow `binds`, `settlement.workspaces` and optional `chief` in strict JSON decoders, and switch positional scripts from piped human output to `--json`.
- Room database migrations 27 and 28 add seat cards and request bindings (version 2 rosters still apply, version 3 adds full card details, and version 1 stays offline-only) -> back up the room before upgrading, keep the backup for rollback, and upgrade all writers together.

### Added and fixed

- Staff multiple numbered advisors and organize captains under peer chiefs.
  Use `card show` to read a seat's brief and `card set` to file instructions.
  A route on a card grants no authority.
- Group `grant list` by class, workspace, seat, rank or origin. A workspace
  filter shows the winners used by `grant check`.
- Filter requests by chief, carry open requests into another room with their
  history, and on explicit `request settle` notify joined askers, bound captains
  and bound chiefs once each (skipping seats that have not joined); `request open --settle`
  notifies only the asker. If the holder is missing, the request goes to the
  asker's chief or the admiral.
- The shift procedures keep independent holds in place after a decision; the
  shipped close-out skill continues to record wakes with no action (with no new
  resident accounting), while the draft Shift ROI design distinguishes an idle
  model wake from an unchanged checkpoint that starts no model turn.

## 0.3.0 - 2026-12-08

Install and update from the command line, a version 2 house rule catalog, an advisor role and
overnight resident and consensus procedures. Request commands now follow `FORMATION_FORMAT`,
and a chief's rank grant for `all` workspaces now covers every workspace. Pre-1.0, so the
minor bump marks the breaking changes listed first.

### Breaking

- Piped request commands (`request list`, `open`, `pass`, `settle` and the rest) follow `FORMATION_FORMAT`, so `FORMATION_FORMAT=json` makes a piped `request list` write JSON and a refusal one coded JSON error -> pass `--json` or set `FORMATION_FORMAT` to pick the output explicitly.
- A chief's rank-targeted grant scoped to `all` workspaces now covers requests from any workspace's seat, and `grant list --seat <chief>` prints `all` in its `WORKSPACE` column; other roles' rank-targeted `all` grants stay scoped to their roster workspace -> review chief rank grants scoped to `all` before installing 0.3.0.
- `house check` and `house load` refuse a grant holder or rule target named `admiral` (`unknown_holder`, `unknown_rank`), and a rule naming more than 32 workspaces (`invalid_workspace`) -> rename the holder or target and split the rule.
- Human `rule list` text escapes control characters -> read `rule list --json` for the raw values.

### Added

- `formation init` installs the skill and hooks embedded in the binary for Claude Code, Codex
  and Antigravity, and creates the Formation home. A receipt records what it wrote, so reruns
  update only owned files, drop files a newer payload retires and keep your edits. It never
  trusts hooks, skips a provider whose Formation plugin is installed and reports a refused
  provider. `make update-plugins` is unchanged.
- `formation update` installs the newest release (`--version` for an exact one, `--check` to
  report only). It replaces only a published release binary, and only with a download whose
  SHA-256 matches the release's; a local build is reported, not replaced. An npm install is
  upgraded through `npm install -g`. It then reruns `formation init` for the providers it had
  installed. When it cannot replace the executable, the report gives a command that checks the
  downloaded asset's SHA-256 before installing it, and it never runs a downloaded script.
  Update checks leave no npm debug or timing files.
- The README setup leads with `npm install -g @orbit-tools/formation` and `formation init`.
- Version 2 house rule catalog. `formation house check` validates a catalog offline and
  `formation house load` replaces the room's house classes, subjects, grants and rules
  together, leaving day grants alone. A rule names a sentence, a subject, one or more
  workspaces (or `all`) and a seat or rank target, and can replace another rule with
  `instead_of`. `house load` reports workspaces no seat is staffed for and warns when a seat's
  rules pass 32 entries or 8 KB.
- `formation rule list` shows active or retired rules, narrowed by `--seat`, `--workspace` and
  `--about`, with `instead_of` exceptions applied and a `not here:` line for rules a workspace
  replaces. `formation rule show <id>` prints one rule.
- Advisor role guidance: a design-doc flow through a draft pull request in the owning
  repository, holds for tasks filed for another workspace, rules for acceptance criteria and
  where captures go.
- Overnight resident mandate: a resident's questions go to decision requests and the
  close-out checks that the owner has a usable decision channel. A new resident gets a night
  crew only when it is new, and shipped resident defaults apply to new mandates.
- Consensus requests: a consensus request is answered by the seats, not by a session.
- Procedures for a workspace with a standing resident seat, including its warning notices and
  a temporary attention watch with carried ownership.
- Roles read and pass down active lesson entries, and the skill advertises lesson requests.
  Scribe lesson tags are checked at close-out, with orphaned, unconfigured and incompletely
  listed tags reported distinctly.
- Every Formation seat retitles its chat on its first turn.
- Codex staffing uses explicit defaults by Formation rank.

### Changed

- Request routing guidance is generated from the CLI's own behavior and checked in the docs,
  so the table of who holds a request by role and parent cannot drift. The mail guidance no
  longer says a chief always handles requests first.
- Withdrawing a grant changes only that grant's revocation fields. Partial catalog reloads
  preserve each unchanged grant or rule section and its provenance: rules-only or subjects-only
  reloads retain house grants, while grants-only reloads retain house rules. Records in a
  changed section are rewritten with new provenance; partial reloads mail only the changes that
  touch authority.
- `house check --help` and the usage docs explain that offline validation cannot confirm
  whether named seats exist; `house load` checks them against the applied roster.

### Fixes

- `formation update` verifies the release asset before replacing the executable, flushes the
  staged binary first, binds the replacement to the running executable and refuses a
  non-Formation executable. It reaps its children on interrupt and uses a cleared
  environment. A missing release, a same-version update, an npm install it cannot confirm it
  owns and an unfinished npm upgrade each get a specific message or failure, and a malformed
  update returns a usage error. When npm defers the upgrade, hooks are still refreshed.
- `formation init` reports a refused provider as skipped, with its reason, alongside
  installable providers. It returns the refusal when no detected provider can be installed.
  `formation update` now shows skipped providers in its human output.
- Grants and watches no longer fail with `mail_identifier_exhausted` after reserving the last
  free envelope ID.
- `watch` probes close their pipes before the reader publishes results, and captured probe
  output is bounded.
- `mail join` bounds its Scribe lookup, names Scribe in process errors and reaps the Scribe
  child when interrupted.
- The CI-read helper honors its probe grace period for GitHub status contexts, passes probe
  values to `jq` with `--arg` or `--argjson` instead of interpolating them into `jq` expressions,
  and validates its numeric grace input before using it in arithmetic.
- `formation-complete` stays visible during skill discovery, and the close-out count clears
  each captain's board first.
- Updated `serde_json` and `pin-project-lite` past a security advisory and a yanked release.

### Distribution

- The `@orbit-tools/formation` npm package moves to 0.3.0 and still installs the matching
  release binary after checking its SHA-256. `npm install -g` is also how `formation update`
  upgrades an npm install. See [RELEASING](RELEASING.md#publish-to-npm).

## 0.2.0

Fixes from the first full QA sweep, an npm package, and output-mode changes that scripts may
notice. No room or store migration change. Pre-1.0, so the minor bump marks the compatibility
changes listed first.

### Compatibility changes

- Output mode resolves `--json`, then `FORMATION_FORMAT`, then stdout's terminal state. In
  auto mode, `roster` and `grant` refusals, including grants-file refusals during `start`, are
  written as the JSON error document when stdout is piped. On a terminal, a refusal stays on
  one stderr line, even when a room path carries line separators.
- In auto mode, a piped `mail log --threads` writes the JSON document, not the table. When no
  thread matches, it prints the stderr notice, writes nothing to stdout and exits successfully.
  JSON mode, selected by `--json` or `FORMATION_FORMAT=json`, still writes the empty envelope.
- A parentless non-chief seat is refused with `request_parent_required` by `request open`.
  Parentless captain, advisor and aide requests still go to the chief, while a chief's
  parentless request goes to the admiral. Before, a chief's request waited on the admiral
  without mailing it. `request pass` also refuses a parentless non-chief seat, while a
  parentless chief passes to the admiral. `request open --settle` bypasses holder routing and
  settles immediately when the caller has authority for the request. Set `reports_to` in the
  version 2 roster for other parentless seats and retry.
- Carried request mail to the admiral is sent as `admiral`, as every other generated request
  notice is.

### Fixes

- Reopening or carrying a request held by the admiral restores its envelope in the admiral's
  inbox, so the inbox matches `request list`.
- `watch wait` keeps the results of probes that finished when another probe is cancelled at the
  deadline, and a wait that is interrupted consumes no items.
- Unprivileged watches keep working when Orbit reports `delivery_stale_base`.
- `grant load` help and the start reference now say that a nonempty `remove_classes` list is
  refused whole, that a reload replaces the room's house classes, and that omitting a class
  does not end a day grant that names it.
- Usage, mail, authority and role guidance now match the CLI: request routing and the parent
  `request pass` needs, how the admiral finds the active room, refusals for unreadable rooms,
  and which envelopes threaded and flat mail logs show.

### Distribution

- The `@orbit-tools/formation` npm package installs the release binary that matches its version
  and checks its SHA-256. It installs nothing on a mismatch, a missing asset or an unsupported
  platform. See [RELEASING](RELEASING.md#publish-to-npm).

## 0.1.0

First release; no earlier published release is assumed.

- Coordinate version 2 rosters, reporting lines, local seat mail, requests,
  grants and watches in a private SQLite room. Version 1 rosters can be
  checked but cannot be applied. A roster does not grant a host route or wake.
- Install the CLI on macOS and Linux (arm64 or x86_64) with the release's
  version-pinned installer, which checks the binary's SHA-256.
- Install Claude Code and Codex skills and hooks from a checkout, with an
  optional Antigravity plugin. Claude staffing needs desktop session tools.
  Codex idle wake needs a current hook binding and local queue. Antigravity
  idle wake is unavailable, and live hook firing is unverified.
- Human tables use the shared CLI kit, short UTC times and declared optional
  column order. If the table still overflows after optional columns are
  dropped, it can drop further rightmost columns. If the single remaining
  fixed column is still too wide, its cell may be shortened. Stderr names
  omitted columns, and JSON retains all fields. See the
  [leading-cell](docs/design/terminal-output/4_decisions.md#oversized-leading-fixed-cell)
  and [remaining-overflow](docs/design/terminal-output/4_decisions.md#remaining-fixed-column-overflow)
  decisions.
- Room selection uses `--room` or `FORMATION_ROOM`, with `FORMATION_HOME`
  controlling named rooms. Join creates a room; other commands refuse a missing
  room. This preparation makes no room or store migration change. Existing
  pre-release room compatibility remains a separate decision;
  do not assume old binaries can safely use a migrated database concurrently.
- Broader terminal-width discussion is deferred. There is no prior published version against which to claim a breaking-change list.

See [usage](docs/usage.md) for configuration and provider limits.
