---
title: Formation — Setup design
owner: claude
created_date: 2026-12-05
updated_date: 2026-12-05
last_validated: 2026-12-05
status: Draft
feature: setup
doc_role: design
type: design
summary: How `formation init` selects providers, places the skill and hooks, owns what it wrote and coexists with the plugins.
tags: [setup]
paths: ["crates/formation/src/command/init.rs", "crates/formation-core/src/app/init/**", "crates/formation-store/src/repository/scaffold.rs"]
related_features: [shift-messaging]
related_artifacts: []
---

# Formation — Setup design

This covers `formation init` as built. Binary upgrades (`formation update`) are a separate change.

## 1. Payload

The CLI handler embeds `plugin/skills/formation/**`, `plugin/hooks/claude.json`, `plugin/hooks/codex.json`, `plugin/hooks.json` and `plugin/plugin.json` with `include_bytes!`. The skill list is written out in the handler with `SKILL.md` last, so the entry point is published after every file it links to. The integration test compares the installed skill with the plugin directory file for file, so a file added to the plugin and not to the list fails CI.

## 2. Providers and targets

Without `--provider`, `init` installs for each provider whose directory exists (`~/.claude`, `~/.codex`, `~/.gemini`); with none found it refuses with `no_provider`. Targets are user scope, matching the plugins:

| Provider | Skill | Hooks |
| --- | --- | --- |
| Claude Code | `$CLAUDE_CONFIG_DIR` or `~/.claude`, `skills/formation/` | groups merged into `settings.json` |
| Codex | `~/.agents/skills/formation/` | groups merged into `$CODEX_HOME/hooks.json` |
| Antigravity | `~/.gemini/config/plugins/formation/skills/formation/` | `hooks.json` and `plugin.json` written whole, the layout `agy plugin install` leaves |

Scripts under `scripts/` are written `0755`, other skill files `0644`, a new hook configuration `0600`; a rewritten file keeps its mode. New directories are `0700`.

## 3. Ownership

`init` takes `init.lock` in the Formation home, reads `init.json`, and for each file:

- missing: written, `created`;
- identical to the payload: `unchanged` (a script missing its execute bits is re-moded, `updated`);
- matching the receipt digest: rewritten, `updated`;
- anything else, a link or a non-file: `preserved`, with the reason.

A file in the receipt that the payload no longer ships is removed when unedited (`removed`) and its directory with it when empty; otherwise `preserved`. Digests are 64-bit FNV-1a: they detect edits, not tampering.

Hook documents are merged as JSON. Per event, Formation's previous groups are replaced in place by the payload's; groups already present are left; if the user removed or changed a previous group, the event is preserved and the file reported `preserved` with the events named. Every other key, event and group is kept. No trust state is written: Codex asks for review and trust of new or changed hooks, and the report's `next` steps say so.

The Formation home gets `rooms/` and `sessions/` when missing. Existing rooms and seats are not read or changed.

## 4. Coexisting with the plugins

`make update-plugins` stays the checkout route. To keep one source of hooks per provider, `init` skips:

- Claude Code when `plugins/installed_plugins.json` lists a `formation@…` plugin;
- Codex when `config.toml` has a `[plugins."formation@…"]` table;
- Antigravity when `~/.gemini/config/plugins/formation` exists and the receipt has no Antigravity entry (an `agy plugin install` copy).

The skip names the uninstall command that hands the provider to `init`.

## 5. Concerns & Honest Limitations

- **Key order.** Merging rewrites `settings.json` or `hooks.json` through `serde_json`, which sorts object keys. Values are preserved; the key order of a file `init` changes is not. An unchanged file is not rewritten.
- **Plugin installed after `init`.** Installing the plugin after `init` leaves both copies of the hooks; `init` skips the provider from then on but does not remove its earlier groups.
- **Codex skill path.** `~/.agents/skills` is where Orbit links skills for Codex discovery; Codex reads it on this host. Other Codex builds were not checked.
- **Antigravity loading.** That Antigravity loads a plugin directory written without `agy plugin install` is unverified; live hook firing there is unverified in any case ([Antigravity guide](../../../plugin/skills/formation/references/provider-antigravity.md)).
- **Path keys.** Receipt keys are absolute paths, so moving `HOME` or `CODEX_HOME` orphans the old entries; they are kept, not cleaned.
