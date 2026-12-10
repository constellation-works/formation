# Decisions, lessons, open items and recurring issues

Use Scribe when configured. Keep the work and formal decisions in Orbit and point to them from the Scribe entry. Search active entries before raising or filing anything. Record the actual author, related session and task. For example:

```sh
scribe entry list --tag open-item --status active
scribe entry add --tag open-item --author "$model" --project "$project" --related "session:$transcript" --related "task:$task" "$item"
scribe entry list --tag issue --status active
```

## Lessons

<!-- Hazard: this procedure branches on Scribe tag list --json rows (source, aliases, orphan rows) and entry list --json (entries, warnings). Before editing a branch, read Scribe tag and entry-list code, enumerate every state (defined, alias, orphan, missing; empty, warned, refused), give each one outcome here and one case in evals/cases.md. -->

A lesson captures what to do, learned while doing work, so the next session on the same kind of work can apply it. Record one Scribe entry under the `lesson` tag with the action, the incident that taught it, and the related record. The session that learned it writes the entry; when a subordinate reports a lesson, its captain writes it.

When Scribe is configured, first run `scribe tag list --json` and check for an effective definition: a row with `source` of `config` or `store` whose `name` is `lesson` or whose `aliases` contains `lesson`. A row named `lesson` with `source: null` is an orphan from old entries, not a definition; look for an effective alias in other rows too. Do not rely on `configured`, which is false for store-defined tags.

A filtered entry list can be empty even when the tag is missing. If `lesson` resolves to an effective definition, including as an alias, run `scribe entry list --tag lesson --status active --json`, read relevant lessons before work, and search before writing a new one. Use the existing definition; do not propose a duplicate tag.

When the definition is an alias, also search legacy entries:

- The `--tag lesson` filter resolves to the canonical tag and matches stored tags exactly, so it omits active legacy entries still stored under the literal `lesson` tag; the orphan `lesson` row in the tag list accounts for them.
- Also run `scribe entry list --status active --json` with no tag filter and take the entries whose stored tag is `lesson`. Without an orphan row this search is unnecessary.
- Read both sets, the canonical and the legacy, and search them together before writing. A legacy entry that covers the action is the existing lesson; do not write a duplicate.
- The unfiltered listing has the same `warnings` rules below. Search only; do not retag or rewrite the legacy entries.

Judge the listing by its `warnings` array, not by whether `entries` is empty: each warning is an omitted record, an entry Scribe could not parse, so it is absent from `entries`. Scribe collects these before it applies the tag and status filters, so a warning can concern a record outside the lesson search. Three outcomes follow:

- Complete: the command succeeds and either `warnings` is empty or every warning is independently shown to concern a record outside the lesson search, one that is not an active lesson. A warning's own text does not show that; another read of the record or its identifier must. A complete empty listing means no active lessons. A complete listing with entries is searched for a lesson that already covers the action; if one does, do not write a duplicate.
- Partial: the command succeeds and at least one warning is not shown to concern a record outside the lesson search. An omitted record could be the active lesson, so the listing cannot establish that no duplicate exists, even when `entries` is empty.
- Refused: the command fails or refuses the read. Nothing is established.

After a partial or refused listing, keep the pending lesson on the captain's Orbit assignment, report the result to the captain's chief (the `reports_to` seat on its card and roster) and do not claim a Scribe entry was written. Record it once a complete listing establishes that no duplicate exists.

If no effective definition resolves `lesson`, including when only an orphan row has that name, or if the tag list fails, do not treat that as an empty lesson list or claim the lesson was recorded. Keep the action, incident and related record on the captain's Orbit assignment and report the missing prerequisite or refusal to the captain's roster `reports_to` chief.

To enable it, propose the `lesson` tag and description to the human; after agreement, follow Scribe's tag maintenance procedure (`scribe tag add lesson --author <your model name> --description 'Learned practices for future work'`), verify the effective definition with `scribe tag list --json` as above, then search the active lessons as above and record the pending lesson only after a complete listing. Report any refusal and retain the pending record.

A lesson records learned practice, not a decision or its rationale. A rule for all code belongs in a standard. Something still wrong belongs in an issue. A trap in a skill's own procedure is fixed in that skill. Where Scribe is not configured, skip lesson recording and reading.

Inside a formation an open item is a request, opened with `formation request open`. It records the asker, the one-line ask, full options, the recommendation with its reason, the record it concerns and its holder. Give the admiral the request id.

When he answers in a seat’s chat, that seat records the answer with `formation request settle <request> --option <label> --admiral --source "<chat and time>"`, which mails each joined asker, bound workspace’s captain and bound division’s chief once each (unjoined seats are skipped; no hand relay). The settled request is the record.

Outside a formation, an open item is a Scribe entry. It identifies the asker, blocking question, full options, recommendation with reason, where the answer must be entered, and affected record. Give the admiral the item ID. Append his exact answer, time and source using `scribe entry update`. Relay it to the owner. The owner retires the item with the result only after carrying the decision out. The aide can list and update items.

Record a durable design, policy or grant under the decision tag. Include who decided, options shown, recommendation, rationale and record. Quote the admiral and give their reason only if stated. A chief or captain records its own reasoning. Supersede a reversal with a new entry. A choice limited to one task stays on that task.

An issue stores the exact recurring fingerprint, what is known, owner and evidence. Append to the matching issue. An accepted issue stays active with its justification, lift condition and the accepted topic (`scribe entry update <id> --add-topic accepted`). Apply and cite it until that condition changes. Notify the sentry of the bounded mute. For a fix, retire with the task or commit. For a decision, open an item pointing to the issue.

Reach for group history with `scribe search --group <id> --kind message` for admiral words and `scribe ask --group <id>` for sourced synthesis.

## Held gates

For each gate the chief or a captain still holds at close (a release go line, a freeze, or a hold that waits on an event), raise one Orbit decision request for the admiral.
- Check each condition against the state at close. The question names each condition still unmet, what it waits on, and the act that follows once all are met: who sends the go line, lifts the freeze or ends the hold.
- Raise it with `orbit.decision` action `raise` on a human-crew task. Confirm the crew with `orbit config show` (a human crew has provider `human`) and `orbit config get crews.<name>.kind`, which answers `human`.
- When no human crew is configured, or more than one exists and none is named, record `capability failure: no human crew configured` or `capability failure: ambiguous human crew`, do not assign an agent crew, and keep the gate held.
- Give two to four options, exactly one `recommended` and first, each with a one-line `label`, a one-line `consequence` and a `risk_tier` of `routine`, `reversible`, `irreversible`, `authority` or `spend`.
- Reuse an open human-crew task that already holds that gate’s question; otherwise file one related to the assignment (`related_to`). Only an `id` the raise returns is a decision: write it, the gate and the act on the assignment.
- A refused raise writes nothing, so record the gate as held with no decision and name the refusal in the handoff.
- Keep the work that waits on the gate held with an Orbit task hold (`orbit.task.update` with `hold`, or `orbit task update --hold-reason … --hold-until …`). A task has one visible hold, newest write wins, and a release clears the whole hold, so a gate never writes or releases the hold on its own. Keep a gate ledger on the task instead.
  - **Read first.** Before any hold write, read the task (`orbit.task.show`) for its hold, tags and ledger comments. Record as `prior hold`, with reason and until copied in full, any hold the ledger does not already name, whichever seat wrote it, and any `no-drain` tag with `hold: null`. A hold whose every named gate is already in the ledger is not prior: two seats on one ledger write matching holds.
  - **Ledger.** Each gate is one task comment (`orbit.task.update` with `comment`) with no length limit: the gate, the decision id, each condition still unmet, what it waits on, the act that follows and who owns it. This comment, not the hold text, is the durable source. When a gate resolves, add a comment saying which gate cleared and the evidence; never edit a gate out of the record.
  - **Hold text.** Rewrite the hold from the ledger after every change, so it names every open blocker and nothing else. Each of `reason` and `until` is one line of at most 240 characters; Orbit rejects more. `reason` names the open gates, short, as `N open: gate-a, gate-b; ledger in task comments`. `until` lists their decision ids. When the full conditions do not fit, `until` says `see ledger` and the ledger carries them. Never truncate a gate out of the ledger to fit.
  - **Release.** The hold clears only when the ledger shows every gate and every prior hold cleared, each with evidence. A bare `no-drain` tag is cleared only by its owner and a release removes it, so while it is open rewrite the hold to name it. When one gate clears while another is open, rewrite the hold to the remaining blockers (`hold` with the remaining reason and until); never send `hold: {}` or `--release-hold`.
  - **Concurrent writers.** Every read is stale by the next write; the order of ledger comments is the revision.
    - To open a gate, append its ledger comment, write the hold from the whole ledger, and read again; rewrite until the hold names every open blocker.
    - **Required coordination for release.** Releasing (`hold: {}` or `--release-hold`) also removes `no-drain`, so preventing an open-admission interval requires one of:
      - a **revision-fenced release** (`expected_revision` / compare-and-set) covering `hold` and `no-drain` removal, so any gate comment or hold write after the `release intent` read rejects the release atomically without clearing `hold` or `no-drain`; or
      - **exclusive serialization** across every seat that can open a gate or release the hold on the task (a shared hold lock, or standing down and confirming every other gate writer idle before one designated owner releases).
    - **With coordination:** append a `release intent` comment, read again (capturing the revision under fencing, or holding the lock), send no release if a gate or prior hold follows the relied-on entry, and otherwise issue the fenced or serialized release. If a fenced release is rejected, re-read the ledger and rewrite the hold for any open gate; `hold` and `no-drain` stay closed throughout.
    - **Fallback when the host cannot provide it:** where `expected_revision` does not guard `hold` and `no-drain` removal (Orbit's `expected_revision` covers comments, status and verdicts only) and no lock serializes concurrent gate writers, send no release while any other writer can still open a gate.
      - Keep the existing hold and `no-drain` intact without inventing an unledgered hold label (which looks like a `prior hold`), append a `release withheld` ledger comment naming the cleared gates and why release waits, and either hand the release to the admiral/operator or wait until every other writer on the task stands down and confirms idle so one owner releases alone.
      - After any serialized or sole-owner release goes out, read once more and, if an unexpected gate is open, write the hold back at once (restoring `no-drain`); report the release only after that read shows a clear ledger.
  - **Why.** Releasing also removes the task's `no-drain` tag, so even a brief interval between an unfenced release and a subsequent reread lets automatic admission observe the task as eligible while a gate is open, and a started run cannot be put back merely by restoring the hold. The hold covers only automatic admission, so the ledger stays readable for anyone who starts the work by hand.
- Do not list the human-crew task in `dependencies`. Orbit completes a decision request on any answer and makes its dependents eligible, so a keep-frozen answer, or a go-line answer given before CI and the freeze clear, would release the work.
- Completing the decision task releases nothing. The seat that owns the act, named in the question, reads the answer, verifies each live gate condition, records the result in the ledger, and releases the hold only under the Release and Concurrent writers rules above. An answer to keep the gate held leaves the hold in place.
- The request sits in the admiral’s queue from the close. The close does not wait for the answer, and no session needs to stay awake.
