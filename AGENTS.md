# Formation agent guide

Formation is a standalone plugin coordinating desktop and headless agent sessions.

## Starting from the template

Keep the template architecture: the CLI maps arguments and outcomes, core apps own decisions, the runtime and composition supply context, and the store owns record access. Reuse that path for new commands, per the Scribe and Orbit refactors; trace changes against [ARCHITECTURE.md](ARCHITECTURE.md) and run the dependency gate before committing.

## Rules

- A roster check grants no routes. Qualify wake on the exact receiving host before exposing it as a capability.
- Start with the [Formation overview](docs/design/0-formation/1_overview.md) for roles, units and authority. Update the [shift-messaging design](docs/design/shift-messaging/2_design.md) once a proposed delivery capability is verified.

## Branching

- Integrate on `agent-main`.

## Gates

- Complete the four [test evidence fields](.github/pull_request_template.md) in the PR body, or in the change record for direct commits. CI checks the fields on ready PRs. Reviewers check the substance.
- Start at the public boundary. Extend an existing table for another input to the same invariant. Justify a unit test under STD-04 §R23. Keep sole security and incident guards under §R25. Compare test times on like runners and use no count ceiling.

- Run the [development gates](docs/development.md) before handoff.

## Code

- Keep the [crate boundaries](ARCHITECTURE.md) intact.

## Contract footprints

- Before implementing a task that changes a listed contract, inspect its paths as a review set. Add every file needing edits to the task's `context_files`; explain why any other listed companion is unaffected. Leave unaffected files untouched.
- When editing a frontmatter-bearing doc from the review set, refresh its `updated_date` per STD-09 §R29.
- Keep existing development gates and review requirements in force.
- Declare the store barrel only with its list: a task that adds, removes or renames a name in the `pub use` list at `crates/formation-store/src/repository/mod.rs` also declares the companion `file:crates/formation-store/src/lib.rs` when that crate-root list changes; otherwise leave that barrel undeclared.
- Declare the output barrel only with its list: a task that adds, removes or renames a `pub(crate) use` at `file:crates/formation/src/output/mod.rs` declares that companion barrel; otherwise leave it undeclared.
- Declare schema companions as affected: changing a named `*_SCHEMA_VERSION` in `crates/formation-store/src/driver/sqlite/schema/mod.rs` also declares `file:crates/formation-store/src/driver/sqlite/mod.rs` (`has_*`) and `file:crates/formation-store/tests/legacy.rs` for predicate and upgrade-evidence review; direct edits declare that file; otherwise leave unaffected undeclared.

| Contract | Code | Usage | Design | Shipped skill |
| --- | --- | --- | --- | --- |
| Request routing | `crates/formation-core/src/app/request/rule.rs` | `docs/usage.md` | `docs/design/delegated-authority/2_design.md`; `docs/design/admiral-seat/2_design.md` | `plugin/skills/formation/references/mail.md` |
| Threaded mail | `crates/formation/src/output/mail.rs` | `docs/usage.md` | `docs/design/mail-log/2_design.md` | `plugin/skills/formation/references/mail.md` |
| Init | `crates/formation-core/src/app/init/`; `crates/formation/src/command/init.rs` | `docs/usage.md`; `README.md`; `npm/README.md` | `docs/design/setup/2_design.md`; `docs/design/setup/4_decisions.md` | `—` |
| Update | `crates/formation-core/src/app/update/mod.rs`; `crates/formation/src/command/update.rs` | `docs/usage.md`; `npm/README.md` | `docs/design/setup/2_design.md`; `docs/design/setup/4_decisions.md` | `—` |
| Rule catalog | `crates/formation-core/src/app/grant/house.rs`; `crates/formation-core/src/app/grant/binding.rs`; `crates/formation-core/src/app/grant/rule.rs` | `docs/usage.md` | `docs/design/rule-catalog/2_design.md` | `plugin/skills/formation/references/start.md` |
| Grant list | `crates/formation/src/command/grant/list.rs`; `crates/formation/src/output/grant.rs` | `docs/usage.md` | `docs/design/delegated-authority/2_design.md` | `plugin/skills/formation/references/authority.md` |
| Seat card | `crates/formation-core/src/app/card/`; `crates/formation/src/command/card/`; `crates/formation/src/output/card.rs`; `crates/formation-store/src/driver/sqlite/schema/card.rs`; `crates/formation-store/src/contract/card.rs`; `crates/formation-store/src/contract/roster.rs`; `crates/formation-store/src/repository/card.rs`; `crates/formation-store/src/repository/roster.rs` | `docs/usage.md` | `docs/design/seat-card/2_design.md` | `plugin/skills/formation/assets/seat-card.md` |
| Seat procedures | `crates/formation-core/src/app/procedure/`; `crates/formation/src/command/procedure/`; `crates/formation/src/output/procedure.rs`; `crates/formation/src/command/roster/close.rs`; `crates/formation/src/output/status.rs` | `docs/usage.md` | `docs/design/seat-procedures/2_design.md` | `plugin/skills/formation/SKILL.md`; `plugin/skills/formation/references/start.md`; `plugin/skills/formation/references/close-out.md` |

<!-- canon:begin -->
<!-- Managed by canon sync; edits inside this block are overwritten. -->
## Standards from the constellation canon

This repository adopts these standards from the `constellation` canon, vendored read-only in `docs/standards/` (each a directory: `STD-nn.md` holds the rules, `why.md` and `checks.md` the reasons and gates):

- `STD-01@7` — [STD-01.md](docs/standards/STD-01-cli-surface/STD-01.md): CLI surface — command grammar, inputs and effects, output modes, errors, help, and golden-tested public surfaces
- `STD-02@16` — [STD-02.md](docs/standards/STD-02-architecture-and-errors/STD-02.md): Architecture and errors — layering, boundaries, typed errors, failure semantics, idiom and naming, logging, and test…
- `STD-03@3` — [STD-03.md](docs/standards/STD-03-concurrency-and-process-safety/STD-03.md): Concurrency and process safety — locks, channels, durable writes, state evolution, subprocess lifecycles, destructive…
- `STD-04@6` — [STD-04.md](docs/standards/STD-04-testing-and-verification/STD-04.md): Testing and verification — test design, hermetic tests, honest gates, docs as contracts, and evidence-based…
- `STD-05@3` — [STD-05.md](docs/standards/STD-05-security-boundaries/STD-05.md): Security boundaries — authority, filesystem containment, child environments, redaction, local network surfaces, supply…
- `STD-06@7` — [STD-06.md](docs/standards/STD-06-design-docs-and-feature-tracking/STD-06.md): Design docs and feature tracking — one folder per feature, a delivery stage separate from doc approval, a generated…
- `STD-09@8` — [STD-09.md](docs/standards/STD-09-project-docs/STD-09.md): Project docs — a shared structure for the README and common repository documentation
- `STD-11@7` — [STD-11.md](docs/standards/STD-11-agent-context/STD-11.md): Agent context — skills, instruction files, and any context an agent rereads
- `STD-12@12` — [STD-12.md](docs/standards/STD-12-source-style/STD-12.md): Language and source style — names, layout and idiom, as a common core with one subgroup per language
- `STD-16@3` — [STD-16.md](docs/standards/STD-16-release-engineering/STD-16.md): Release engineering

Follow them; they are normative. To deviate from a rule, record a decision in this repository's design docs citing `STD-nn@<version> §Rn` and list it under `[[adopt.deviation]]` in `canon.toml`; never edit `docs/standards/` (`sh docs/standards/check.sh` enforces this).
Reviewers check every change against the adopted standards and report violations as `STD-nn §Rn` with file:line evidence.
If a vendored standards file is wrong, attach a patch for the canon to the task and stop; never sync from a local canon clone.
Profile: [cli, rust, service, stateful]
Principles v1: [principles/principles.md](docs/standards/principles/principles.md)
<!-- canon:end -->
