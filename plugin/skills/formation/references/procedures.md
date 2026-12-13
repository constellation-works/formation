# Seat procedures

A version 3 house catalog may give a role **startup** and **closing duties**. Formation tracks each duty's evidence; it runs no step itself. Without procedures, each phase reads `no_steps`, which never means `complete`.

## Read duties

- Run `formation procedure list` for every rostered seat's duties, one row per duty; filter with `--seat`, `--phase start|close` or `--workspace`, and add `--history` for attempts.
- Run `formation procedure show <seat>` for one seat's readiness and both phases.
- Read the `procedure` lines of `formation status` for each seat's readiness, phase state and satisfied/total count. A seat that never joined shows `absent`.
- Count one duty per assigned workspace for a duty scoped to `assigned_workspaces`: a captain paired with two workspaces has two. A seat with no assigned workspace shows that duty blocked, never done.
- Treat `not_ready` as a startup still open. Mail, recovery and evidence stay available; do not report the seat ready.

## Record evidence

Run every write from your own seat's session. Add `--phase` or `--workspace` when a step names more than one open duty.

| Duty evidence | What satisfies it | Command |
| --- | --- | --- |
| `self_report` | Your report (`reported`) | `formation procedure report <step> --evidence-ref <ref>` |
| `peer_review` | A different joined seat's review (`verified`) | `formation procedure verify <step> --seat <claimant> --target <source> --revision <version> --evidence-ref <ref>` |
| `independent_reader` | A registered reader's complete read (`verified`) | `formation procedure verify <step> --reader` |

- Report only your own duty, and only what you did. A report never counts as verified.
- Verify another seat's duty only after reading the named source at that revision. Add `--empty` only when the complete scoped review found nothing.
- Expect `--reader` to be refused when the runtime registers no reader for the step; do not substitute a report or a review for a reader duty.
- Run `formation procedure block <step> --reason <text>` for your duty that cannot proceed, and `formation procedure waive <step> --reason <text>` for an explicit exception. Both stay unsatisfied.
- Never report, block, waive or verify a duty to make a phase look complete.

## Start

1. After joining, run `formation procedure show <seat>` and work each startup duty.
2. Tell your parent while you are `not_ready`, naming each blocked duty and its reason.
3. A chief reports each `not_ready` or `absent` seat and its blocked duties in the start report.

## Close

1. The closing chief runs `formation roster close` from its own session; the first attempt opens every seat's closing duties.
2. Each seat checks `formation procedure list --seat <seat> --phase close` and reports, gets verified or blocks each of its duties, giving its chief a next action for each one left.
3. A clean close needs every closing duty satisfied. Otherwise the close refuses with `closing_duties_pending` and lists each item as `SEAT/STEP` or `SEAT/WORKSPACE/STEP`; a missing workspace assignment is `SEAT/@missing-workspace/STEP`.
4. When the work cannot finish this shift, close incomplete only with an explicit handoff:

```sh
formation roster close --handoff-owner <owner> --handoff-reason "<reason>" \
  --unresolved <item> --next-action "<next action>"
```

   - Repeat `--unresolved` and `--next-action` as a pair for every listed item; `handoff_mismatch` means an item is missing, unknown or repeated.
   - `formation procedure handoff` takes the same flags and closes the room the same way.
   - Waived, blocked, unreadable and absent duties stay in the handoff. Record its owner, reason and items on your assignment.
5. Check `formation status`: it keeps showing the incomplete close and its items for the next shift.
