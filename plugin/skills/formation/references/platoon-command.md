# Platoon command

Use this procedure for an explicitly opted-in version 2 group. Supply `--cli-version 2` on each group operation. Read `group show <group> --json` to verify the target. An open shared-store group reports `source: home_group`. Resolve ambiguous group or repository identities with the general before a write.

## Open and staff the group

1. Read the order, repository owners and workspace selectors. Check active claims, resident coverage, drain posture and any prior handoff already available. Preserve existing holds and reconcile an overlap with its owner. An inspection, plan or delegated message confers no authority to change a drain or move a claim.
2. Resolve provider, model and effort for each seat from the general's current order, the house lineup, then examples for that provider. Read the [host references](#host-pickup-and-title) for the actual hosts. Keep any seat with an unspecified or unavailable model pending and name the action that would fill it.
3. Draft a version 1 JSON platoon plan. Put one battalion under the human general. The opening chat takes its colonel seat. Define each repo's platoon with its actual provider and `attack` or `defend` mode. An attack platoon starts with a squad under a sergeant. A defend platoon starts with its lieutenant. An advisory major reports directly to the colonel and has no command assignment. Add companies only as authorized. Use [the v2 unit entries](../assets/units.yaml) for scope and hierarchy.
4. Set up the Formation home's `duty.toml` before opening. Run `formation duty check`. Give `[duty.global]` and full-rank tables such as `[duty.lieutenant]` any needed `starting`, `during` and `closing` instructions as quoted strings. Global instructions precede rank instructions. The group pins the checked text and digest at opening, and edits apply to later groups. Follow the binding and grant checks independently of those instructions.
5. Run `formation --cli-version 2 group check < plan.json`. Verify the expected agents, tree and unresolved vacancies, and record the stable opening attempt key. Open with `formation --cli-version 2 group add --attempt <key> < plan.json`. If Scribe returned a group ID, pass `--scribe-id <id>` on that call. Without Scribe, let Formation allocate the local ID. In a retry reuse the key, exact plan, title and original Scribe ID if supplied. On conflict preserve the existing group and resolve identity with the general.
6. Read the group and join `0-colonel` from the opening chat if still unbound. Start only admitted, fully specified planned seats using `formation --cli-version 2 group start <group> --seat <seat>`, repeating `--seat` as needed. Follow the recorded action for a manual pickup. Check actual session, provider, model and effort individually. Read `formation --cli-version 2 status --group <group>` to report the tree, requested transitions, pickup gaps, live ownership and escalations.

### Worked mixed-provider order

The general asks for Orbit and Formation in attack mode, Scribe and Canon in defend mode, Codex for Orbit and Scribe, Claude for Formation and Canon, and an architecture advisor. Use the following initial plan and fill the lineup before pickup.

```json
{
  "version": 1,
  "units": [
    { "id": "hq", "kind": "battalion" },
    { "id": "orbit", "kind": "platoon", "parent": "hq", "repo": "orbit", "provider": "codex", "mode": "attack" },
    { "id": "formation", "kind": "platoon", "parent": "hq", "repo": "formation", "provider": "claude", "mode": "attack" },
    { "id": "scribe", "kind": "platoon", "parent": "hq", "repo": "scribe", "provider": "codex", "mode": "defend" },
    { "id": "canon", "kind": "platoon", "parent": "hq", "repo": "canon", "provider": "claude", "mode": "defend" }
  ],
  "advisors": [{ "id": "architecture", "rank": "major", "subject": "architecture" }]
}
```

The offline expansion returns one human general and eight agent seats. They are `0-colonel`, `0-maj-architecture`, `orbit-lt`, `formation-lt`, `scribe-lt`, `canon-lt`, `orbit-sgt-1` and `formation-sgt-1`. All four platoons report to the colonel at opening. Supply the authorized lineup and check the plan again before pickup. Keep either missing model or missing start capability visible in the handoff to the general.

## First turn and active work

- Read `formation --cli-version 2 roster show <seat> --group <group> --json` and `formation --cli-version 2 duty show <seat> --assigned --group <group> --json`. Use the database binding and see [the version 2 brief](../assets/seat-card.md#version-2-brief). A verified adapter pickup binds the seat. For an explicitly pending manual join, run `formation --cli-version 2 mail join <seat> --group <group>` in the target session, then follow the recorded pickup check. A previous binding needs the authorized, generation-checked replacement path.
- The lieutenant owns repository attention unless a verified standing owner already holds it. Keep one owner and one writer per scope. Qualify wake on the actual destination host and keep one reader lease with standbys. Use [the attention probe](../scripts/attention-read.sh) with the owner-qualified workspace and [the CI probe](../scripts/ci-read.sh) with the repository and base. Route results to the verified owner. Report missing pickup or a watch gap with an action and owner.
- Raise unresolved asks from sergeant to lieutenant, then captain if one actually commands that platoon, then colonel. A major advises the colonel. The colonel brings unresolved decisions to the general. Before settling, check actual class, workspace, grant and limits. The general's direct questions can be answered in place.
- Review command load at six platoons. Six quiet defend platoons can stay independent. Three busy attack platoons may warrant an earlier company. Use open request age, missed follow-ups, repeated interventions and cross-repository decisions as evidence. A captain commands at most five platoons. Verify the receiving captain's pickup, revision, grants, held requests and watch ownership before moving a platoon.
- Reinforce only with a bounded scope, accepting owner and exit condition. A sergeant can use two concurrent private helpers within its own squad and provider, each with a disjoint scope. They use host subagent tools and report back to the sergeant. Their capacity counts toward the squad. Use a separate planned seat if a role needs an independent assignment or mailbox. Keep existing effects, holds and writers fenced when changing mode or retiring units.
- Check that the owning task records the actual crew and orchestrator. The [record check](../scripts/record-check.sh) accepts a host-qualified workspace and `<task id>=<crew>` for either workflow. File scope and evidence on the owning task.

## Host pickup and title

`group start` uses the selected provider's Formation host adapter. A verified response supplies the real session identity. Keep one visible prefix `[<group>] <seat>: <short scope>` and use the existing host rename path for the session that actually holds the seat. When rename is unavailable, report it once and keep the verified binding. Headless seats can omit visible titles. Use the [Codex](provider-codex.md), [Claude](provider-claude.md) or [Antigravity](provider-antigravity.md) lifecycle reference only for the corresponding host and available operations. Legacy seat card and takeover directions apply to legacy rooms.

## Evidence and close

Use the workspace's `tmp/` for disposable files. To preserve evidence, save and verify the stored artifact before deleting scratch. Use `--visibility handoff` for an artifact meant for an authorized successor. Keep the originating group and artifact IDs, recorded originating seat, occupant generation and verification outcome on the owning record.

```sh
formation --cli-version 2 artifact add ./tmp/verification.log --group <group> --visibility handoff
formation --cli-version 2 artifact show <artifact> --group <group> --verify
```

From a joined seat in the successor group, verify the original with `formation --cli-version 2 artifact show <artifact> --group <origin> --successor --verify`. Keep the citation `GROUP/ARTIFACT`; if validation or access fails, report the gap and leave dependent work pending.

On authenticated close direction, stop admitting new group work through the authorized owner, preserve unrelated holds and reconcile privately assigned tasks from the leaves up. Check current claims, lease state, pending starts, mode handoffs, required duties and reviewed evidence. A successful independent duty verification records the exact stored artifact and seat generation. Suspend the group with `formation --cli-version 2 group update <group> --revision <revision> --suspend` and use the returned revision for closure. Use the owner-established external admission fence and prepare the close inventory against that suspended revision with required artifact IDs and the writer check. Save the inventory as an artifact and verify it before the close.

```sh
formation --cli-version 2 group close <group> --revision <revision> --inventory <artifact> --confirm
```

If required evidence remains missing, read the refusal's exact gap IDs. For authorized incomplete close, bind each gap to an accepting successor and next action using their saved acceptance artifact, then include `--incomplete <reason>`. An unverified or expired writer fence leaves closure pending. Record the returned closure revision and whether it was verified or incomplete. Preserve the stored artifact and historical seat records through cleanup.
