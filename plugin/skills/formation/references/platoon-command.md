# Platoon command

Use this procedure for an explicitly opted-in version 2 group. Supply `--cli-version 2` on each group operation. Read `group show <group> --json` to verify the target. An open shared-store group reports `source: home_group`. Resolve ambiguous group or repository identities with the general before a write.

## Open and staff the group

1. Read the order, repository owners and workspace selectors. Check active claims, resident coverage, drain posture and any prior handoff already available. Preserve existing holds and reconcile an overlap with its owner. An inspection, plan or delegated message confers no authority to change a drain or move a claim.
2. Resolve provider, model and effort for each seat from the general's current order, the house lineup, then examples for that provider. Read the [host references](#host-pickup-and-title) for the actual hosts. Keep any seat with an unspecified or unavailable model pending and name the action that would fill it.
3. Draft a version 1 JSON platoon plan with one battalion. The opening chat takes its colonel seat. Set each repository's provider and mode. An attack platoon starts with a squad and a defend platoon with its lieutenant. A major advises the colonel. Add companies only as authorized. See the [v2 unit entries](../assets/units.yaml).
4. Set up the Formation home's `duty.toml` before opening. Run `formation duty check`. Give `[duty.global]` and full-rank tables such as `[duty.lieutenant]` any needed `starting`, `during` and `closing`
   instructions as quoted strings. Global instructions precede rank instructions. The group pins the checked text and digest at opening, and edits apply to later groups. Follow the binding and grant checks
   independently of those instructions.
5. Run `formation --cli-version 2 group check < plan.json`. Verify the expected agents, tree and unresolved vacancies, and record the stable opening attempt key. Open with `formation --cli-version 2 group add --attempt <key> < plan.json`. Pass the group ID Scribe returned with `--scribe-id <id>` if available. Otherwise Formation allocates a local ID.
6. In a retry reuse the key, exact plan, title and original Scribe ID if supplied. On conflict preserve the existing group and resolve identity with the general.
7. Read the group and join `0-colonel` from the opening chat if still unbound. Start only admitted, fully specified planned seats using `formation --cli-version 2 group start <group> --seat <seat>`, repeating
   `--seat` as needed. Follow the recorded action for a manual pickup. Check actual session, provider, model and effort individually. Read `formation --cli-version 2 status --group <group>` to report the tree,
   requested transitions, pickup gaps, live ownership and escalations.

### Worked mixed-provider order

The general asks for Orbit and Formation in attack mode, Scribe and Canon in defend mode, Codex for Orbit and Scribe, Claude for Formation and Canon, and an architecture advisor. In this example the house supplied the permitted model and effort for each seat. Explicit squad entries set each sergeant's model and effort.

```json
{
  "version": 1,
  "units": [
    { "id": "hq", "kind": "battalion", "provider": "claude", "model": "opus", "effort": "high" },
    { "id": "orbit", "kind": "platoon", "parent": "hq", "repo": "orbit", "provider": "codex", "mode": "attack", "model": "sol", "effort": "high" },
    { "id": "formation", "kind": "platoon", "parent": "hq", "repo": "formation", "provider": "claude", "mode": "attack", "model": "opus", "effort": "high" },
    { "id": "scribe", "kind": "platoon", "parent": "hq", "repo": "scribe", "provider": "codex", "mode": "defend", "model": "sol", "effort": "medium" },
    { "id": "canon", "kind": "platoon", "parent": "hq", "repo": "canon", "provider": "claude", "mode": "defend", "model": "sonnet", "effort": "medium" },
    { "id": "orbit-squad-1", "kind": "squad", "parent": "orbit", "seat": "orbit-sgt-1", "model": "terra", "effort": "medium" },
    { "id": "formation-squad-1", "kind": "squad", "parent": "formation", "seat": "formation-sgt-1", "model": "sonnet", "effort": "medium" }
  ],
  "advisors": [{ "id": "architecture", "rank": "major", "subject": "architecture", "provider": "claude", "model": "opus", "effort": "high" }]
}
```

The offline expansion returns one human general and eight agent seats. They are `0-colonel`, `0-maj-architecture`, `orbit-lt`, `formation-lt`, `scribe-lt`, `canon-lt`, `orbit-sgt-1` and `formation-sgt-1`. All
four platoons report to the colonel at opening. Supply the authorized lineup and check the plan again before pickup. Keep either missing model or missing start capability visible in the handoff to the general.

## First turn and active work

- Read `formation --cli-version 2 roster show <seat> --group <group> --json` and `formation --cli-version 2 duty show <seat> --assigned --group <group> --json`. Use the database binding and [the version 2 brief](../assets/seat-card.md#version-2-brief).
- A verified adapter pickup binds the seat. For a pending manual join, run `formation --cli-version 2 mail join <seat> --group <group>` in the target session, then follow the recorded pickup check. A previous binding needs the authorized, generation-checked replacement path.
- The lieutenant owns repository attention unless a verified standing owner already holds it. Keep one owner and one writer per scope. Qualify wake on the actual destination host and keep one reader lease with
  standbys. Use [the attention probe](../scripts/attention-read.sh) with the owner-qualified workspace and [the CI probe](../scripts/ci-read.sh) with the repository and base. Route results to the verified
  owner. Report missing pickup or a watch gap with an action and owner.
- Raise unresolved asks from sergeant to lieutenant, then captain if one actually commands that platoon, then colonel. A major advises the colonel. The colonel brings unresolved decisions to the general. Before settling, check actual class, workspace, grant and limits. The general's direct questions can be answered in place.
- Review command load at six platoons. Six quiet defend platoons can stay independent. Three busy attack platoons may warrant an earlier company. Use open request age, missed follow-ups, repeated interventions
  and cross-repository decisions as evidence. A captain commands at most five platoons. Verify the receiving captain's pickup, revision, grants, held requests and watch ownership before moving a platoon.
- Reinforce only with a bounded scope, accepting owner and exit condition. A sergeant can use two concurrent private helpers within its own squad and provider, each with a disjoint scope. They use host subagent
  tools and report back to the sergeant. Their capacity counts toward the squad. Use a separate planned seat if a role needs an independent assignment or mailbox. Keep existing effects, holds and writers fenced
  when changing mode or retiring units.
- Check that the owning task records the actual crew and orchestrator. The [record check](../scripts/record-check.sh) accepts a host-qualified workspace and `<task id>=<crew>` for either workflow. File scope and evidence on the owning task.

## Host pickup and title

`group start` uses the selected provider's Formation host adapter. A verified response supplies the real session identity. Keep one visible prefix `[<group>] <seat>: <short scope>` and use the existing host rename path for the session that holds the seat. If rename is unavailable, report it once. Headless seats can omit visible titles.

Use the [Codex](provider-codex.md), [Claude](provider-claude.md) or [Antigravity](provider-antigravity.md) lifecycle reference for the corresponding host. Legacy seat card and takeover directions apply to legacy rooms.

## Evidence and close

Use the workspace's `tmp/` for disposable files. To preserve evidence, save and verify the stored artifact before deleting scratch. Use `--visibility handoff` for an artifact meant for an authorized successor. Keep the originating group and artifact IDs, recorded originating seat, occupant generation and verification outcome on the owning record.

```sh
formation --cli-version 2 artifact add ./tmp/verification.log --group <group> --visibility handoff
formation --cli-version 2 artifact show <artifact> --group <group> --verify
```

From a joined seat in the successor group, verify the original with `formation --cli-version 2 artifact show <artifact> --group <origin> --successor --verify`. Keep the citation `GROUP/ARTIFACT`; if validation or access fails, report the gap and leave dependent work pending.

On authenticated close direction, stop admitting new group work through the authorized owner and preserve unrelated holds. Reconcile work from the leaves up. Check claims, leases, pending starts, mode handoffs, required duties and reviewed evidence. Record independent duty verification against the stored artifact and seat generation.

Suspend the group with `formation --cli-version 2 group update <group> --revision <revision> --suspend`. Use the returned suspended revision to save and close. The external owner must hold an active admission fence for that revision. The system administrator configures the independent verifier and owner declaration. See the [close inventory and fence contract](https://github.com/constellation-works/formation/blob/agent-main/docs/usage.md#closing-a-version-2-group).

```sh
formation --cli-version 2 artifact add ./tmp/close.json --group <group> --revision <revision>
formation --cli-version 2 artifact show <artifact> --group <group> --verify
formation --cli-version 2 group close <group> --revision <revision> --inventory <artifact> --confirm
```

For authorized incomplete close, include `--incomplete <reason>`. For each exact gap ID, include `item`, `successor`, `next_action` and `acceptance` in the inventory. The successor saves a JSON acceptance artifact naming the same `group`, suspended `revision` and `item`. Cite their artifact as `GROUP/ARTIFACT`.

An unverified or expired writer fence leaves closure pending. Record the final revision and returned outcome. Preserve the stored artifacts and historical seat records through cleanup.

## Pick up a prior group

At opening use the local operator terminal to pin a prior group. Let Formation select an unambiguous match or use `group add --from <closed-group>` with the usual version and attempt flags. Record the returned source and closure revision. A retry uses that same source. Report unavailable history or an ambiguous choice before briefing seats.

Use `formation --cli-version 2 group handoff <prior-group> --unit <platoon> --markdown` from a joined successor seat for a scoped brief. Read the same snapshot with `--json`. For each unresolved item, check its current repository, claim holder and authority with the live owner. Record the oldest unresolved action and hand it to the actual successor.

If the candidate PR already merged, record its merge and drop the old review instruction. If a grant expired, retain the need for a current grant. If a claim is active, preserve its owner and sequence around it. If an owner is offline or evidence cannot be verified, label the gap and leave dependent work pending. Keep the archive and drain controls with their existing owners.
