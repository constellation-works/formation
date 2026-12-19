# Roster commands

| Command | Use when |
| --- | --- |
| `formation roster check` | Validate a roster draft offline before applying it. |
| `formation roster apply --room <room>` | Store the full version 3 (or version 2) roster in an existing room when the lineup is ready or has changed. |
| `formation roster show [<room>]` | See who is staffed in one room, their reporting lines and live presence. |
| `formation roster list [--status active|closed]` | Find open or closed formations under the home. |
| `formation roster close [--room <room>]` | Mark a formation ended during close-out. |

## Check a roster

1. Use the admiral’s roster file as input to the offline checker.

   ```sh
   formation roster check --json < "$roster_file"
   ```

2. Report the counts from stdout. For example, `{"version":1,"seats":4,"routes":5}` means the draft has four seats and five directed routes. On failure, report the CLI diagnostic so the admiral can correct the draft.

Keep the check offline. Joining seats and authorizing messages require a separate admiral request.

## Apply a roster

Version 3 adds optional top-level `skill` and `house_rules` paths (one-line
absolute paths), an optional `workspaces` map (`<ws>: {"selector", "repo", "base"}`)
and an optional `crew` string on each seat. Version 2 remains accepted by
`roster apply` (adding `advisor` and `reports_to`), though a version 2 file with
version 3 fields is refused as an unknown field. Version 1 remains valid for
offline `roster check` only.

When applying the roster is authorized, run:

```sh
formation roster apply --room "$room" --json < "$roster_file"
```

Apply accepts versions 2 and 3 on an existing room. It replaces the prior
roster, stores `routes` (printed on seat cards as `may message`), reports seat
and route counts, and leaves session bindings, mail and watches intact.
Stored routes and roster entries grant no message routes or authority.

## View a room

Use `formation roster show [<room>] [--json]` to see reporting lines, seat
metadata and live presence with undelivered mail. Omit the room to use the
calling session's joined room. Planned seats that have not joined and joined
seats absent from the roster are identified. This read does not renew presence.

Version 2 and 3 seats accept optional `model`, `effort` and `record` strings
(version 3 adds `crew` and room-level `skill`, `house_rules` and `workspaces`,
which `formation card show` reads; `roster show` itself is unchanged).

Use `formation roster list [--status active|closed] [--json]` to list home
rooms newest first, with opening and closure stamps, seat counts, workspaces
and the latest presence. Unreadable rooms are reported on stderr.

## Close a room

Run `formation roster close [--room <room>]` from the opening chief's session
(or the admiral's terminal) after the formation has ended; any other caller
is refused with `opening_chief_required`. It records the seat and time,
defaults to the joined room and reports the original stamp on subsequent
calls. `roster show` reports closure and last presence. Closed rooms still
take mail but have no watches.

A nonempty watch set makes `roster close`
refuse with `watches_active`; stop the reader and remove every watch before
retrying. `roster apply` refuses with `room_closed`.
