# Proactive suggestions

Use this guide when an ordinary conversation reveals a recurring multi-session coordination problem and the user has not named Formation.

## Natural-language cues and best-fit offers

Suggest only the single best fit for the cue, phrased in plain user terms with a brief reason:

| Recurring cue in conversation | Best-fit Formation offer |
| --- | --- |
| Coordinating several AI sessions or repositories by hand each session | Start a structured shift with roles, assignments and seat cards ([units](units.md), [startup](start.md)) |
| Copy-pasting status updates or manually polling CI and queues across sessions | Connect cross-provider seat mail or register a shared room watch ([seat mail](mail.md)) |
| Relaying blockers or decisions back and forth between sessions | Open a routed request to the seat's assigned holder per the tested request routing table ([authority](authority.md)), with optional advisor advice |
| Repeatedly approving the same routine class of decision in one shift | Propose a bounded day grant or a standing house-catalog grant diff for operator approval ([authority](authority.md)) |
| Repeating the same coordination constraint across shifts | Propose a standing rule in the house catalog diff for future shifts ([startup](start.md)) |
| Learning a reusable practice from an incident during work | Record a lesson so future sessions apply it ([decisions and issues](records.md#lessons)) |
| A long-running coordination session nearing context limits or changing hands | Write a handoff and refresh cleanly without losing state ([continuity](continuity.md)) |

## Distinctions to preserve

- **Guidance vs. authority:** A standing rule or lesson shapes how a seat works and grants no authority. Only a verified grant (`formation grant check`) or an operator settlement authorizes a decision.
- **One-shift order vs. durable policy:** A temporary instruction for today belongs on the shift order or seat card. A recurring multi-shift policy belongs in a house-catalog diff approved by the operator.
- **Lesson vs. binding rule:** A lesson captures a learned practice from work. A standing rule is a house-catalog entry (`formation house load` / `rule list`) that binds targeted roles and workspaces once approved.

## Boundaries and suppression

- Offer at most **one** concrete suggestion with its reason, at a natural pause. Never pitch a list of features or interrupt ongoing execution.
- Skip a suggestion when the cue is a one-off or low-signal, or when it was already answered, tracked or declined in the session. Offer each specific suggestion at most once per session: if it was already offered, skip it on later pauses even when the user did not answer and nothing was tracked.
- **No implicit authorization:** A suggestion alone authorizes no action, writes no catalog, and expands no grant. When the user gives an explicit instruction, follow the normal Formation procedure directly without asking for repeat permission.
- **Respect the request chain:** Follow the [tested request routing table](https://github.com/constellation-works/formation/blob/agent-main/docs/design/delegated-authority/2_design.md#request-routing-table). Subordinate seats (captains, advisors, lieutenants, sergeants, sentries) do not prompt the operator directly in chat for new rules, staffing or grants; route each proposal through its assigned holder (lieutenant through captain, captain through chief). Never infer or expand grants.

## Examples

### Positive example

Situation: Across two turns, the operator asks a chief to remind workspace captains to route blockers through the chief instead of pinging the operator directly.

Good suggestion: *"You’ve asked captains to route blockers through the chief twice. Should I propose that as a standing rule in the house catalog diff for future shifts?"*

Why it fits: One concrete offer, plain user terms, names the reason, keeps policy changes behind an operator-approved diff, and distinguishes a standing rule (guidance) from authority.

### Counterexample

Situation: During an active bug fix, a captain sees the operator approve two routine merges in a row and posts in the operator's chat: *"Since you approved those twice, should I grant myself merge and release authority and also set up watches and a trio?"*

Why it fails: A subordinate seat bypasses its chief to prompt the operator directly, infers and expands grants (including an admiral-reserved class), bundles multiple feature pitches, and interrupts active work.
