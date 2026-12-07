---
title: "Vision: a channel that settles into its pathways"
owner: claude
created_date: 2026-11-16
updated_date: 2026-12-06
status: Draft
feature: 0-formation
doc_role: vision
summary: "Where Formation leads: the channel for directives, requests and information between the layers of a one-to-many-to-many-to-many network, tuned by use so that useful flow settles into confident pathways, useless kinds are pruned and a new project comes to receive what bears on it. Formation is only the channel and adds or removes no node."
---

# Vision: a channel that settles into its pathways

Bearing: a direction, not a commitment. The operator set the direction on 2026-12-06,
and [The outcome](#the-outcome) states that adopted direction in this document's words;
the operator's own wording is kept in the private record, not here. The rest of that
section and [the questions after it](#questions-the-direction-leaves-open) are Claude's
draft, which the operator has not reviewed. Nothing here is approved to build. The
committed design is [2_design.md](2_design.md); the network it runs on is
[references/network.md](references/network.md).

An earlier direction, a self-regulating formation modelled on the immune system, was
accepted on 2026-11-16 and removed from this page on 2026-12-06 at the operator's word
([decision](4_decisions.md#formation-is-the-channel-and-adds-or-removes-no-node)).

## The outcome

Work with agents grows by layers: one person with one session, one with many, then one
with many orchestrators that each run many. The work is now being shaped into a fourth
layer, one to many to many to many. Formation is part of that shape. On 2026-12-06 the
operator described it as the channel for directives, requests and information between
the new layers of the network.

The direction is a channel that tunes itself. The operator wants it adjustable toward
optimization: cut noisy, redundant and low-value flow, and let the flow settle into the
best pathways between nodes, until it is robust and high-signal with no waste. The
operator compares this to brain cells, where frequent interactions make stronger
connections. Here, frequent useful interactions should make a pathway more confident, and
kinds of message with no usefulness should be pruned. When a new node joins, such as a new
project, it should in time receive the information that bears on it from the other nodes.

The picture is the cortex of a system, and Formation is not the whole of it. Nodes are not
added or pruned in reaction to events; that is what Orbit and the layers below do. A node
is added on purpose, for a new tool or a new endeavour, by the operator or the advisors.
Within that picture Formation is only the channel, and has no part in adding or pruning
nodes.

### What it is

The channel between the layers. Three things travel on it: directives down, requests up,
and information in any direction. A node is a point that sends and receives: a seat, and
at the scale this direction is about, a project. A pathway is a kind of message going
from one node to another.

Each pathway carries a confidence that use moves. A message that was useful to the node
that received it raises it. A kind of message that is never useful on a pathway stops
being sent there.

### Who it is for

- The operator at the top, whose attention is the scarcest thing in the network.
- Every node below, which pays a turn to read each message it receives.
- A project that joins later and should not need its routing written by hand.

### What it is not

- A way to add or remove nodes. A node at this level is added on purpose, for a new tool
  or a new endeavour, by the operator or the advisors. Starting and stopping work in
  reaction to load belongs to Orbit and the layers below. What Formation strengthens and
  prunes is flow between the nodes that exist.
- A broadcast. Sending everything to everyone is the state this direction leaves.
- A count of traffic. Frequency alone strengthens nothing; a busy pathway that nobody
  acts on is noise.
- A change to who may decide. A message is a request and never approval
  ([rules](references/network.md#rules)), and a confident pathway carries information
  faster without carrying any authority.
- The work itself. Orbit runs and records the work; Formation carries what the nodes say
  to each other about it.

### What done looks like

1. The share of delivered messages that the receiving node acted on, answered or cited
   rises, and the share read and dropped falls.
2. The same information does not reach a node twice by two routes.
3. A kind of message that was never useful to a node stops arriving there, and the record
   shows when it stopped and on what evidence.
4. A new project, with no routing written for it, comes to receive what bears on it from
   the other projects, and does not receive the rest.
5. Nothing reaches the operator that is not for the operator to decide.
6. A seat stopping or a pathway going quiet loses no message that needed an answer.

### The smallest version that proves it

No tuning is built. For one shift, each delivered envelope is marked with what became of
it: acted on, answered, cited, or dropped. The mail log already holds the envelopes
([mail-log](../mail-log/1_overview.md)). From that record one kind of message on one
pathway is pruned by hand, and the next shift shows whether anything was missed.

This answers the question everything else rests on: whether "useful" can be told at all,
cheaply and from the record. If it cannot, no pathway can be given a confidence.

### What would change the direction

- Judging a message's usefulness costs more turns than the waste it removes.
- The flows pruned for being rare turn out to be the ones an incident needs. Then
  frequency is the wrong weight, even with usefulness beside it.
- Pathways never settle because the projects change faster than confidence builds.

## Questions the direction leaves open

1. **What counts as useful, and who says so?** The node that received the message, the
   outcome of the work it touched, or the operator.
2. **What is the unit that strengthens?** A pair of nodes, a kind of message, or a kind
   on a pair. The outcome names both pathways and kinds of message.
3. **How does a rare and vital message survive pruning?** An alarm that fires once a year
   has no frequency to earn confidence with.
4. **Does pruning reach directives and requests, or only information?** A directive the
   chain of command sends, and a request only its recipient can settle, may need a
   pathway that use cannot close.
5. **What does a new project receive on its first day?** Everything, nothing, or what a
   similar project receives.
6. **Does a pruned kind come back?** And how fast does an unused pathway fade.
7. **Where does the tuning live?** In Formation's mail, or in Orbit, where the record of
   what the work became is kept.

## Not yet verified

Operational assumptions carried forward from skill trials that remain unverified against recorded runs in this repository (the earlier skill section marks detached native-message delivery and a solo captain's own attention reads as verified, so this list omits them):

- **Unverified — remaining CLI executor actions across owner, follower, and desktop routes:** Owner-route task approval, ship, run reads, requeue, and attention were observed, and routine enablement is documented as something an agent session cannot do; which remaining CLI executor actions honor operator capability on the owner and through a follower or desktop route (especially landing, drain control, remaining recovery actions, and routine control) is unverified.
- **Unverified — sergeant native source repair and refresh:** Native source repair and refresh performed by a sergeant for a red or conflicting pull request (distinct from an earlier orchestrator source-repair run) is unverified.
- **Unverified — sentry attention-wait grant and waking kinds:** An unprivileged attention probe holds no operator capability and a captain's federated attempt was refused; whether a sentry can mint and use an attention-wait grant, and exactly which attention kinds wake it, is unverified.
- **Unverified — sergeant heartbeat hold and intervening mail:** Wait durations above 55 minutes have not been trialled; whether a sergeant's periodic heartbeat maintains the hold over a full night and whether intervening mail wakes it is unverified.
- **Unverified — chief periodic merged-PR review and routing across a full shift:** Whether the chief's periodic merged-pull-request review and routing work through a full shift is unverified in recorded shift runs.
- **Unverified — attached polling waking a parent at every child turn end:** Provider-specific evidence differs and remains incomplete: on Codex Desktop (build 26.1120.41243), an idle parent showed no new turn three minutes after a child completed, and none 41 seconds after a child completed following an explicit collaboration message; the formation overview states that an idle parent is woken once none of its children is still working, but whether an attached poller wakes its parent at every child turn end is unverified in a recorded run.
- **Unverified — hourly digest for older review-waiting items and duo sentry mail turn cost:** Empty sentry turns during a five-hour run were not counted; whether hourly digest rules for older review-waiting items leave a usable captain wake, and whether direct duo sentry mail has tolerable turn cost, is unverified.
- **Unverified — read-only lieutenant worktrees and component-local staffing:** Project-root restrictions for some starts are known; whether a read-only lieutenant can use an isolated worktree, and whether component-local staffing loads the expected project instructions, starts subordinates there, and addresses lifecycle controls across projects, is unverified.
- **Unverified — self-clear restoration and chief fallback timer across compaction:** Self-clear itself was demonstrated while the first handoff recovery attempt failed; whether self-clear restores the handoff and Scribe seat, and whether the chief's fallback timer survives compaction, is unverified.
- **Unverified — Scribe group close after opener clear:** Whether Scribe group close works from the original opener after it clears, and how the older model-backed close, shell issues, or substitute approval flow apply to the current Scribe command, is unverified.
- **Unverified — typed-turn exclusion and group-open related-task syntax:** Whether peer messages and scheduled prompts stay excluded from the operator's typed-turn record, and whether Scribe group-open related-task syntax works on a live store (no verified live use is recorded in this repository), is unverified.

## References

**Project-internal**

- [Formation overview](1_overview.md) — maps the project, its roles and its mechanisms.
- [Formation design](2_design.md) — records the current formation model and its build boundary.
- [Session network](references/network.md) — describes message routes, authority rules and open questions.
- [Mail log](../mail-log/1_overview.md) — describes the durable envelope record used by the smallest proof.
- [Direction decision](4_decisions.md#formation-is-the-channel-and-adds-or-removes-no-node) — records the retired historical direction and the current channel boundary.
