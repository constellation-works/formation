# Authority

Formation records who may decide. It does not change what a host or tracker permits.

- [Classes](#classes)
- [Check before you settle](#check-before-you-settle)
- [Raise a decision](#raise-a-decision)
- [Hold a request](#hold-a-request)
- [Record the general's answer](#record-the-generals-answer)
- [Day grants](#day-grants)
- [The house catalog](#the-house-catalog)

## Classes

| Class | Covers | Default holder |
| --- | --- | --- |
| `repair` | Retry a check, repair a pull request you own, clear a plain pilot finding, file a fix or friction | Sergeant, or the lieutenant if there is none |
| `ship` | Approve a fix, an approved design, a non-breaking refactor or a small feature | Lieutenant |
| `land` | Land a reviewed pull request | Lieutenant |
| `staffing` | One reinforcement for a repository | Colonel |
| `design`, `breaking`, `direction`, `release` | Designs and major features; breaking changes; product, security, cost and irreversible acts; releases, tags and publishing | General |
| `operator` | Anything that needs the operator's identity, installing a plugin, starting a drain | General |
| `override` | Use the tracker's operator override on one refused command, for work already yours | Nobody, until granted |
| `credentials`, `grant` | Sign-ins and secrets; giving or taking authority | General. Never granted |

Captains and majors have no default. A house file can add classes.

## Check before you settle

```sh
formation grant check --seat <seat> --class <class> --workspace <repo> --group <group>
```

Act only on what it returns, and only within its `limit`. Check each repository the decision binds. A refusal means you do not decide it.

`grant list --seat <seat>` is a summary. It can leave out a grant that covers every repository, so an absent line is not a refusal. `grant list --class <class>` shows who holds a class.

Retired seats hold no authority. `grant check` returns `seat_retired` for them,
and active grant lists omit their entries. `grant list --history` keeps their
recorded grants and withholds.

The most specific entry wins: a seat before a rank, a named repository before `all`, a day grant before the house file, the house file before the default. A tie goes to the later entry. If they were entered together, a withhold wins.

After mail about changed authority, check again before acting. The mail is a notice, not a grant.

## Raise a decision

```sh
formation request open --class <class> --record <task or pull request> \
  --ask "<one sentence>" --option "a: …" --option "b: …" --recommend a --workspace <repo> --group <group>
```

- Give two to four options and one recommendation.
- `--record` names what the decision is about. If it has no task or pull request, use your own record, or your unit's name if you have none.
- Add `--blocking` if your work has stopped.
- The target always counts. Use `--workspace <repo>` for the target and repeat `--binds <repo>` for additional repositories. With only `--binds`, the first repository is the target. With neither, it is your first assigned repository or `all` if you have none.
- Check the target even on an earlier request whose `binds` omit it. A target or binding of `all` requires the general's decision. Only a permitted seat may relay that answer.
- It goes to your superior. A sergeant's goes to its lieutenant, a lieutenant's to its captain or the colonel, and a captain's or major's to the colonel. The colonel's goes to the general.
- Keep the affected work on hold and carry on with the rest.
- `ruling_exists` means this record already has a decision. Read it. If your question still stands, open it again with `--after <request>`.
- If you may decide it yourself, add `--settle <option>` to record the decision in one step. This needs a named repository, never `all`.
- If a request is refused, nothing was stored. Report the refusal. It is no reason to go around your superior.

## Hold a request

```sh
formation request settle <id> --option <label> --note "<grant and reason>" --group <group>
formation request pass <id> --recommend <label> --note "<why>" --group <group>
```

Settle it if it binds only named repositories and a checked grant covers every one of them. Otherwise pass it up with what you found. A request that binds `all` always goes up to the general, whatever grant you hold. Settling mails everyone it affects, so do not relay it.

## Record the general's answer

Only the opening colonel may relay the general's answer to a `grant` request. For any other class, the seat the general told can record the answer. Use the following command when you may relay it.

```sh
formation request settle <id> --option <label> --general --source "<chat and time>" --group <group>
```

The record and its mail say `general, relayed by <your seat>`, and `self-entered` if you asked. It stays your report of the general's words. The colonel's log to the general lists these with `request list --relayed`, `grant list --relayed`, `rule list --relayed` (active) and `rule list --relayed --retired` (retired, including retirements a seat recorded).

If the general overturns a decision, run `request reopen <id> --general`. That command takes no `--source`, so put the general's words and where they were said on your record.

From a terminal, the general needs neither flag. Use `--general` only for words the general really wrote to you.

## Day grants

```sh
formation grant add --to <rank or seat> --class <class> --workspace <repo or all> --limit "<limit>" --source "<chat and time>" --group <group>
formation grant revoke <id> --group <group>
```

- Only the joined opening colonel and the general from a terminal can add, withhold or revoke a grant or load the catalog. The colonel must cite the general's words in `--source` for a grant or withhold.
- If the general grants authority in another seat's chat, that seat opens a `grant` request. The opening colonel records the answer and cites the request when entering the grant.
- Ask the general to use a terminal for a grant to the opening colonel or a change that widens its authority, including a change to the winning entry. A refused change leaves records and mail alone.
- `grant withhold` takes the same flags and removes a default.
- `grant add` and `grant withhold` refuse retired seat targets. Rank targets skip retired seats.
- Day grants end with the group. Never copy one into the house catalog or renew one yourself.

## The house catalog

A TOML or JSON file of the general's standing choices: extra classes, withholds and rules. `house load` puts it into the group. `house check` checks it without a group.

- The general approves each change to it as a diff. No command edits it.
- It cannot give authority, change a built-in class or give a class to a rank. If one entry is refused, the whole file is. Report the `code` and go on without it.
- Reloading keeps unchanged withholds under their original writer and leaves day grants alone.
- Use `formation grant list --history --group <group>` to see who entered and who removed a grant or withhold. Add `--json` for timestamps and the origin of each action. An unknown writer stays unknown. Check current authority with `grant check`.
- `rule list --seat <seat>` shows the rules that bind a seat. A rule says how to work. It never permits a decision.
