# Open a group

You are the colonel, in the chat where the general gave the order.

- [1. Read the order](#1-read-the-order)
- [2. Look before staffing](#2-look-before-staffing)
- [3. File the records](#3-file-the-records)
- [4. Write and check the plan](#4-write-and-check-the-plan)
- [5. Open the group and take your seat](#5-open-the-group-and-take-your-seat)
- [6. Load authority and rules](#6-load-authority-and-rules)
- [7. Start the seats](#7-start-the-seats)
  - [Host references](#host-references)
- [8. Report](#8-report)
- [Pick up the last shift](#pick-up-the-last-shift)

## 1. Read the order

Find each repository, its mode, its provider and any majors. Each repository gets one platoon.

- **Attack:** a squad does the work. The platoon opens with a lieutenant and one sergeant.
- **Defend:** automation works the backlog and the lieutenant handles exceptions. The platoon opens with a lieutenant alone.

Take a missing mode from the house file, then ask. Platoons report to you unless the general asks for companies.

Choose each seat's model and effort from the first of these that names one, and note which it was:

1. The general's order.
2. The house file.
3. The example table for that host: [Claude](provider-claude.md#example-models), [Codex](provider-codex.md#example-models).

If the host cannot run that model, leave the seat unfilled and report it. Never swap in another. A platoon stays on one provider.

## 2. Look before staffing

- **Repositories.** `orbit.workspace.list` gives each owner and its host-qualified selector, `hm_<owner>/ws_<name>`. Settle any ambiguous name with the general first.
- **Attention.** Read `orbit.attention` with `limit: 1` for the counts, `orbit.resident.list` for standing seats, and open warnings with `orbit.notice.list` (`kind: ["warn"]`).
- **Standing seat or resident.** If one owns a repository's attention, it keeps it until the general pauses it and its live shift has ended. See [standing seats](colonel.md#standing-seats-and-residents).
- **Drains and claims.** Note running drains, active claims and holds. Leave them as they are.
- **The last shift.** Find it with `formation group list` and read its [handoff](#pick-up-the-last-shift). Also read the Scribe group and Orbit records it names.

## 3. File the records

File these in the coordination workspace the house file names. If none is named, ask the general once where they go. Without Orbit, skip this step and leave `record` unset. Set `crew` and `orchestrator` together, to the registered crew that matches the model the seat runs on.

| Record | Title | Tags |
| --- | --- | --- |
| Yours | `[orchestration]: formation <repos> - <family>` | `orchestration`, `formation-day` |
| Each lieutenant and captain | `[orchestration]: <repo or company> - <family>` | `orchestration`, its name |
| Each major | `[advisor]: formation <group> - <family>` | `advisor` |

A sergeant works on the task it is given and needs no record. Claim yours in one update: `status: "in-progress"`, `plan`, `crew`, `orchestrator`. The others claim theirs on their first turn. If no registered crew matches a model, tell the general once and leave the field as filed.

## 4. Write and check the plan

Read definitions offline with `formation unit kinds`. To inspect an existing
group, use `formation unit list --deployed --group <group>`. `--group` applies
only with `--deployed`; bare `unit list` rejects it. Avoid bare `unit list` in
scripts. Only after this warning ships in a published release can the general
separately approve a default cutover.

```json
{
  "version": 1,
  "units": [
    { "id": "hq", "kind": "battalion", "provider": "claude", "model": "opus", "effort": "high" },
    { "id": "orbit", "kind": "platoon", "parent": "hq", "repo": "orbit", "provider": "codex", "mode": "attack", "model": "sol", "effort": "high" },
    { "id": "orbit-squad-1", "kind": "squad", "parent": "orbit", "seat": "orbit-sgt-1", "model": "terra", "effort": "medium" },
    { "id": "scribe", "kind": "platoon", "parent": "hq", "repo": "scribe", "provider": "claude", "mode": "defend", "model": "sonnet", "effort": "medium" }
  ],
  "advisors": [
    { "id": "architecture", "rank": "major", "subject": "architecture", "provider": "claude", "model": "opus", "effort": "high" }
  ]
}
```

This gives five agent seats: `0-colonel`, `0-maj-architecture`, `orbit-lt`, `orbit-sgt-1` and `scribe-lt`. Name the squad only to set its sergeant's seat, model or effort. An attack platoon gets one anyway. To name your own seat, set `seat` on the battalion.

```sh
formation duty check
formation group check < plan.json
```

`duty check` reads `duty.toml` in the Formation home. The group keeps the text it reads now, so later edits apply to the next group. `group check` counts the seats and starts nothing. Add `--json` to list them. Fix the plan until both are what the general asked for.

## 5. Open the group and take your seat

Where Scribe is configured, open its group first with the general's typed line. Pass the full ID as `--scribe-id` to let `mail join` add each session to Scribe, which can save its typed messages. For a local group, omit the Scribe command and flag.

```sh
scribe group open --kind formation --project "$project" --title "$title" --quote "$typed_line"
formation group add --attempt <key> --scribe-id <id> --title "<repos>" < plan.json
formation mail join --group=<group> -- <your seat>
```

- Choose any `--attempt` key and write it on your record. To retry, repeat the same key, plan, title and ID. You get the same group back.
- `<your seat>` is the seat with rank `colonel` in the table that `group add` prints. It is `0-colonel` unless the plan set another.
- Join before anything else that changes the group. An unjoined session is refused with `unauthorized_session`.
- Read what binds you, as every seat does: run the `duties` command printed by `formation roster show --group=<group> -- <your seat>` for your assigned duty text, then `formation rule list --seat=<your seat> --group=<group>` for the rules that bind you. The printed command uses `--group=<group>` for a leading-hyphen group and `-- <your seat>` for a leading-hyphen seat; the always-safe equivalent is `formation duty show --assigned --group=<group> -- <your seat>`.
- Retitle this chat `[<group>] <your seat>: <repos>` and write the group ID on your record.
- Set each seat's record and crew: `formation roster update <seat> --record <task> --crew <crew> --title "<scope>" --group <group>`.

## 6. Load authority and rules

```sh
formation house load --group=<group> < <house catalog>
formation rule list --seat=<your seat> --group=<group>
formation grant add --to <seat> --class <class> --workspace <repo> --limit "<limit>" --source "<chat and time>" --group <group>
formation grant list --group <group>
```

Load the catalog if the house file names one, then read your rules back: the read in section 5 ran before the load, so a new group's catalog rules show only now. Report any `warnings` and `unstaffed_workspaces` it prints. Only the opening colonel may load or record grants from a seat. Cite the general's words and where they gave them. If the load or a grant would expand your own authority, ask the general to make the change from a terminal. Grants from the last shift ended with it.

Open requests from an earlier group can be carried over. For a closed group, the general does that from a terminal:

```sh
formation request carry --from <closed group> --group <group>
```

## 7. Start the seats

```sh
formation group start <group>
```

Add `--seat <seat>` to start only some. Formation asks the host adapter, `formation-host-<provider>`, to open each chat. Read the outcome for each seat:

| Outcome | What to do |
| --- | --- |
| `launched` | Started by the host this run and verified. Nothing more |
| `reconciled` | Verified by its session, with no new launch. Nothing more |
| `online` | Verified. Nothing more |
| `manual` | A pending manual start. No adapter is installed, which is common. Open the chat yourself with the host's own tool, as the [host reference](#host-references) says. Its whole first message is `formation seat <seat> <group>` |
| `joined` | The chat took the seat by hand and no adapter could check it. Confirm its model and effort yourself. The human summary counts it under `joined (unverified)`, separately from `awaiting manual start`; JSON `pending_manual` still includes it |
| `failed` | Read `action`. To accept a different model or effort, change the seat with `roster update` first |
| `uncertain` | Run the command in `action`. Do not open another chat: one may already be running |

When you open chats yourself, open majors first, then lieutenants, then sergeants. Start only seats the general authorized. When a seat has joined, **detach it** from this chat if the host links the two, so its turn ends do not interrupt you. It reports by mail.

### Host references

[Claude](provider-claude.md), [Codex](provider-codex.md), [Antigravity](provider-antigravity.md).

## 8. Report

Run `formation status --group <group>` and tell the general:

- who is online, with each model and where the choice came from;
- which seats are unfilled, and what would fill them. `status` counts a pickup gap for each seat that is neither online nor retired (pending, starting, offline or failed), and for each seat with a replacement pending, even while its incumbent is online;
- what carried over, and what needs a decision now.

Then follow [colonel](colonel.md).

## Pick up the last shift

Formation links a new group to the last closed one when it opens. If two could fit, or to choose one yourself, the general runs `group add` from a terminal with `--from <closed group>` and the same attempt key and plan. An agent session is refused with `predecessor_operator_required`.

```sh
formation group handoff <closed group> --markdown
formation group handoff <closed group> --unit <repo> --markdown
```

A closed legacy group has no handoff here. Read its Scribe group and Orbit records instead.

Check every item against the live repository before you pass it on. If a pull request has merged, drop the instruction to review it. If a grant has ended, ask for a new one. If a claim is active, leave it with its owner. Say what you could not check.
