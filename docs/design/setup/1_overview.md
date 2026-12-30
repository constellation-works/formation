---
title: Formation — Setup
owner: claude
created_date: 2026-12-05
updated_date: 2026-12-30
last_validated: 2026-12-05
status: Draft
feature: setup
doc_role: overview
stage: building
next: Verify init and update from the npm package once a release carries them.
type: design
summary: `formation init` installs the binary's embedded skill and provider hooks, and `formation update` installs a verified release and reruns init.
tags: [setup]
paths: ["crates/formation/src/command/init.rs", "crates/formation-core/src/app/init/**", "crates/formation-store/src/repository/scaffold.rs"]
related_features: [shift-messaging]
related_artifacts: []
---

# Formation — Setup

Today `formation init` installs the skill and hooks on a host. The unbuilt [standing-groups design](../standing-groups/2_design.md) would add a separate step to register a project’s group file.

Formation reached a host only through `make update-plugins` from a checkout, so a binary installed through npm or the release installer had no skill and no hooks. `formation init` installs both from the binary itself, the way `scribe init` and `orbit init` do for their tools.

[Design](2_design.md) · [Decisions](4_decisions.md)

## 1. Motivation

The npm package and the checksum installer ship only the executable. Without the skill a session cannot staff a shift; without the hooks no seat receives mail on a turn. Building from a checkout to get them defeats the point of a packaged binary.

## 2. Core Concepts

- **Payload**: the plugin's skill, Claude and Codex hook files, and Antigravity manifest and hooks, embedded at build time.
- **Receipt**: `<Formation home>/init.json`, a digest of each file and each hook group `init` wrote, per provider.
- **Owned**: a file whose bytes still match its receipt digest, or a hook group still present exactly as recorded. Only owned things are updated or removed.
- **Preserved**: anything else at a target path, left as it is and reported.

## 3. At a Glance

| Concern | File | Task |
|---------|------|------|
| Embedded payload and arguments | [command/init.rs](../../../crates/formation/src/command/init.rs) | `formation init` |
| Provider selection, home layout, receipt | [app/init/mod.rs](../../../crates/formation-core/src/app/init/mod.rs) | `formation init` |
| Provider layouts and plugin detection | [app/init/provider.rs](../../../crates/formation-core/src/app/init/provider.rs) | `formation init` |
| Hook merge | [app/init/hook.rs](../../../crates/formation-core/src/app/init/hook.rs) | `formation init` |
| Release resolution, ownership, verification, converge | [app/update/mod.rs](../../../crates/formation-core/src/app/update/mod.rs) | `formation update` |
| curl, OpenSSL and init children | [command/update.rs](../../../crates/formation/src/command/update.rs) | `formation update` |
| Provider directory file access | [repository/scaffold.rs](../../../crates/formation-store/src/repository/scaffold.rs) | `formation init` |

## Task References

- `formation init` change — added the command.
- `formation update` change — added the command and the npm-first README.
