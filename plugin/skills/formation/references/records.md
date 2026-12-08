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

After a partial or refused listing, keep the pending lesson on the captain's Orbit assignment, report the result to `0-chief` and do not claim a Scribe entry was written. Record it once a complete listing establishes that no duplicate exists.

If no effective definition resolves `lesson`, including when only an orphan row has that name, or if the tag list fails, do not treat that as an empty lesson list or claim the lesson was recorded. Keep the action, incident and related record on the captain's Orbit assignment and report the missing prerequisite or refusal to `0-chief`.

To enable it, propose the `lesson` tag and description to the human; after agreement, follow Scribe's tag maintenance procedure (`scribe tag add lesson --author <your model name> --description 'Learned practices for future work'`), verify the effective definition with `scribe tag list --json` as above, then search the active lessons as above and record the pending lesson only after a complete listing. Report any refusal and retain the pending record.

A lesson records learned practice, not a decision or its rationale. A rule for all code belongs in a standard. Something still wrong belongs in an issue. A trap in a skill's own procedure is fixed in that skill. Where Scribe is not configured, skip lesson recording and reading.

Inside a formation an open item is a request, opened with `formation request open`. It records the asker, the one-line ask, full options, the recommendation with its reason, the record it concerns and its holder. Give the admiral the request id. When he answers in a seat’s chat, that seat records the answer with `formation request settle <request> --option <label> --admiral --source "<chat and time>"` and relays it to the owner. The settled request is the record.

Outside a formation, an open item is a Scribe entry. It identifies the asker, blocking question, full options, recommendation with reason, where the answer must be entered, and affected record. Give the admiral the item ID. Append his exact answer, time and source using `scribe entry update`. Relay it to the owner. The owner retires the item with the result only after carrying the decision out. The aide can list and update items.

Record a durable design, policy or grant under the decision tag. Include who decided, options shown, recommendation, rationale and record. Quote the admiral and give their reason only if stated. A chief or captain records its own reasoning. Supersede a reversal with a new entry. A choice limited to one task stays on that task.

An issue stores the exact recurring fingerprint, what is known, owner and evidence. Append to the matching issue. An accepted issue stays active with its justification, lift condition and the accepted topic (`scribe entry update <id> --add-topic accepted`). Apply and cite it until that condition changes. Notify the sentry of the bounded mute. For a fix, retire with the task or commit. For a decision, open an item pointing to the issue.

Reach for group history with `scribe search --group <id> --kind message` for admiral words and `scribe ask --group <id>` for sourced synthesis.
